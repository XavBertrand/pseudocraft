"""Test the strict allowlist (separate from any application tests)."""
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location("scope", Path(__file__).with_name("core-v2-scope.py"))
scope = importlib.util.module_from_spec(spec)
spec.loader.exec_module(scope)


def modified(path):
    return (path, "100644", "100644", "M")


class Scope(unittest.TestCase):
    def test_isolated_code_and_documentation(self):
        self.assertTrue(scope.allowed([
            modified("crates/pseudocraft-engine/src/admission/mod.rs"),
            modified("tools/engine-v2-bench/Cargo.lock"),
            modified("benchmarks/core-v2/convergence.md"),
        ]))
        self.assertFalse(scope.allowed([]))
        self.assertFalse(scope.allowed([modified("benchmarks/core-v2/convergence.md")]))

    def test_mixed_and_frozen_files(self):
        source = modified("crates/pseudocraft-engine/src/lib.rs")
        for path in (
            "Cargo.toml", "Cargo.lock", "apps/desktop/src-tauri/Cargo.toml",
            "crates/anonym-core/src/lib.rs", "scripts/build-portable-windows.ps1",
            ".github/workflows/legal-product-acceptance.yml",
            ".github/scripts/core-v2-scope.py",
            "benchmarks/legal-fr-acceptance-v2/corpus.py",
            "benchmarks/core-v2/captures/s2-acceptance-v2.json.gz",
            "benchmarks/core-v2/run.py", "tools/engine-v2-bench/reference/core-v2-first-replay.json",
            "crates/pseudocraft-engine/build.rs", "crates/pseudocraft-engine/.cargo/config.toml",
            "crates/pseudocraft-engine2/src/lib.rs",
        ):
            with self.subTest(path=path):
                self.assertFalse(scope.allowed([source, modified(path)]))

    def test_non_regular_files_and_rename_outside_scope(self):
        source = "crates/pseudocraft-engine/src/lib.rs"
        for mode in ("120000", "160000", "100755"):
            self.assertFalse(scope.allowed([(source, "100644", mode, "T")]))
        self.assertFalse(scope.allowed([
            ("apps/desktop/src-tauri/src/lib.rs", "100644", "000000", "D"),
            (source, "000000", "100644", "A"),
        ]))


if __name__ == "__main__":
    unittest.main()
