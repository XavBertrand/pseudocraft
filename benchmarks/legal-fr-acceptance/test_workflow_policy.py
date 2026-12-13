"""Exercise the actual isolated Bash policy steps, without needing Actions."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import textwrap
import unittest

ROOT = Path(__file__).resolve().parents[2]


def script(path, label):
    rest = path.read_text(encoding="utf-8").split(label, 1)[1]
    raw = rest.split("        run: |\n", 1)[1]
    body = []
    for line in raw.splitlines():
        if line and not line.startswith("          "):
            break
        body.append(line)
    return textwrap.dedent("\n".join(body))


@unittest.skipUnless(shutil.which("bash"), "execute with the same Bash as the Linux CI gate")
class Policy(unittest.TestCase):
    def workflows(self):
        return sorted(ROOT.glob(".github/workflows/legal-product-acceptance*.yml"))

    def test_exact_candidate_and_bootstrap_scope(self):
        for workflow in self.workflows():
            step = script(workflow, "Resolve frozen bootstrap or the actual candidate")
            for pr, branch, repo, event, requested, expected in (
                ("47", "test/legal-product-acceptance", "XavBertrand/pseudocraft", "pull_request", "", "6f69bcc"),
                ("49", "test/legal-product-acceptance-v2", "XavBertrand/pseudocraft", "pull_request", "", "6f69bcc"),
                ("49", "test/legal-product-acceptance-v2", "fork/pseudocraft", "pull_request", "", "a" * 40),
                ("50", "feat/next", "XavBertrand/pseudocraft", "pull_request", "", "a" * 40),
                ("", "develop", "", "workflow_dispatch", "b" * 40, "b" * 40),
            ):
                with self.subTest(workflow=workflow.name, pr=pr, repo=repo):
                    with tempfile.TemporaryDirectory() as tmp:
                        out = Path(tmp) / "output"
                        e = dict(os.environ, HEAD_SHA="a" * 40, HEAD_REPOSITORY=repo,
                                 GITHUB_REPOSITORY="XavBertrand/pseudocraft", HEAD_BRANCH=branch,
                                 PR=pr, EVENT=event, REQUESTED_SHA=requested, GITHUB_OUTPUT=str(out))
                        subprocess.run(["bash", "-ec", step], env=e, check=True)
                        actual = dict(line.split("=", 1) for line in out.read_text().splitlines())
                        self.assertTrue(actual["candidate_sha"].startswith(expected))
                        self.assertEqual(actual["infrastructure_only"] == "true", expected == "6f69bcc")

    def test_verified_product_failure_is_allowed_only_in_qualified_modes(self):
        for workflow in self.workflows():
            # The integration job is a stable CI contract; its display labels aren't.
            step = script(workflow, "\n  integration:\n")
            v2 = workflow.name.endswith("-v2.yml")
            cases = [
                # infra, product, bootstrap, mode, core check, verdict, enforced, allowed
                ("success", "failure", "true", "", "skipped", "product_failure", "product_failure", True),
                ("success", "failure", "false", "", "skipped", "product_failure", "product_failure", False),
                ("success", "failure", "false", "product", "skipped", "product_failure", "product_failure", False),
                ("success", "failure", "false", "feat/engine-v2-foundation", "success", "product_failure", "product_failure", False),
                ("failure", "failure", "true", "", "skipped", "product_failure", "product_failure", False),
                ("success", "failure", "true", "", "skipped", "product_failure", "", False),
                ("success", "skipped", "true", "", "skipped", "product_failure", "product_failure", False),
                ("success", "success", "false", "product", "skipped", "pass", "pass", True),
            ]
            for mode in ("core_v2", "core_v2_foundation"):
                cases.extend([
                    ("success", "failure", "false", mode, "success", "product_failure", "product_failure", True),
                    ("failure", "failure", "false", mode, "success", "product_failure", "product_failure", False),
                    ("success", "failure", "false", mode, "success", "product_failure", "", False),
                    ("success", "success", "false", mode, "success", "product_failure", "product_failure", False),
                    ("success", "cancelled", "false", mode, "success", "product_failure", "product_failure", False),
                ])
                if v2:
                    for missing in ("failure", "skipped", "cancelled", ""):
                        cases.extend([
                            ("success", "failure", "false", mode, missing, "product_failure", "product_failure", False),
                            ("success", "success", "false", mode, missing, "pass", "pass", False),
                        ])
            for infra, product, bootstrap, mode, core, verdict, enforced, allowed in cases:
                with self.subTest(workflow=workflow.name, mode=mode, infra=infra,
                                  product=product, core=core, enforced=enforced):
                    e = dict(os.environ, INFRASTRUCTURE=infra, PRODUCT=product,
                             BOOTSTRAP=bootstrap, CORE_MODE=mode, CORE_CHECK=core,
                             VERDICT=verdict, ENFORCED=enforced)
                    result = subprocess.run(["bash", "-ec", step], env=e,
                                            stdout=subprocess.DEVNULL, check=False)
                    self.assertEqual(result.returncode == 0, allowed)

    def test_product_job_stays_red_on_verified_failure(self):
        for workflow in self.workflows():
            step = script(workflow, "Keep a failed product red")
            for verdict, allowed in (("product_failure", False), ("", False), ("pass", True)):
                with self.subTest(workflow=workflow.name, verdict=verdict):
                    result = subprocess.run(["bash", "-ec", step], env=dict(os.environ, VERDICT=verdict),
                                            stdout=subprocess.DEVNULL, check=False)
                    self.assertEqual(result.returncode == 0, allowed)
