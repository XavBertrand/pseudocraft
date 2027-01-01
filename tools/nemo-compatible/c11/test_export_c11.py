"""Regression tests for the pinned C11 checkpoint's PEFT representation."""
from contextlib import contextmanager
import json
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import export_c11 as c11

LAYER = "encoder.encoder.layer.0.attention.self"
SHORT = ["value_proj", "query_proj"]
FULL = sorted(f"{LAYER}.{m}" for m in SHORT)
KEYS = [f"base_model.model.{m}.lora_{side}.weight" for m in FULL for side in "AB"]


class C11AdapterTest(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        root = Path(work.name)
        self.run = root / "g25-C11"
        self.adapter = self.run / "adapter-000200"
        self.adapter.mkdir(parents=True)
        plan = root / "plan.json"
        c11.write(plan, {"runs": [{"id": "g25-C11", "architecture": "g25", "rank": 4,
                                  "seed": 42, "updates": 200, "loss_balance": "cell_mean",
                                  "negative_pool": "hard"}]})
        self.digest = c11.sha(plan)
        self.cfg = dict(peft_type="LORA", r=4, lora_alpha=8, bias="none", modules_to_save=None,
                        target_modules=SHORT)
        c11.write(self.run / "run-summary.json", dict(binding=dict(plan_sha256=self.digest, run="g25-C11"),
                                                     updates=200, best_restored=True, best_update=200, best=.74))
        c11.write(self.run / "best.json", dict(step=200, score=.74, metric="micro/exact/f1",
                                              adapter=self.adapter.name))
        self.manifest = self.run / (self.adapter.name + ".json")
        self.weights = self.adapter / "adapter_model.safetensors"
        self.weights.write_bytes(b"synthetic stand-in; safe_open is mocked")
        self.record()

    def record(self):
        c11.write(self.adapter / "adapter_config.json", self.cfg)
        c11.write(self.manifest, dict(base_revision=c11.REV,
            files={p.name: dict(bytes=p.stat().st_size, sha256=c11.sha(p)) for p in self.adapter.iterdir()}))

    def verify(self, keys=KEYS):
        @contextmanager
        def safe_open(filename, *, framework, device):
            self.assertEqual((Path(filename), framework, device), (self.weights, "pt", "cpu"))
            yield SimpleNamespace(keys=lambda: keys)
        with patch.object(c11, "PLAN", self.digest), patch.dict(sys.modules, {"safetensors": SimpleNamespace(safe_open=safe_open)}):
            return c11.source_adapter(self.run)

    def test_peft_short_suffixes_from_c11(self):
        self.assertEqual(self.verify(), (self.adapter, self.manifest, 200))

    def test_full_paths_still_supported(self):
        self.cfg["target_modules"] = FULL
        self.record()
        self.assertEqual(self.verify(), (self.adapter, self.manifest, 200))

    def test_suffixes_cannot_adapt_head(self):
        with self.assertRaisesRegex(ValueError, "hors encodeur"):
            self.verify(KEYS + ["base_model.model.boundary_head.query_proj.lora_A.weight"])

    def test_missing_lora_tensor_rejected(self):
        with self.assertRaisesRegex(ValueError, "A/B manquante"):
            self.verify(KEYS[:-1])

    def test_missing_qv_projection_rejected(self):
        with self.assertRaisesRegex(ValueError, "paire de projections"):
            self.verify(KEYS[:2])

    def test_modified_config_rejected_before_weights(self):
        path = self.adapter / "adapter_config.json"
        path.write_text(json.dumps({**self.cfg, "target_modules": FULL}))
        with self.assertRaisesRegex(ValueError, "fichier C11 non conforme"):
            self.verify()

    def test_other_suffixes_rejected(self):
        self.cfg["target_modules"] = SHORT + ["key_proj"]
        self.record()
        with self.assertRaisesRegex(ValueError, "target_modules hors"):
            self.verify()


if __name__ == "__main__":
    unittest.main()
