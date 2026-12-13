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

    def test_product_red_is_only_waived_after_a_real_verdict_on_bootstrap(self):
        for workflow in self.workflows():
            step = script(workflow, "Require infrastructure, and product acceptance outside the two bootstrap PRs")
            for infra, product, bootstrap, verdict, enforced, allowed in (
                ("success", "failure", "true", "product_failure", "product_failure", True),
                ("success", "failure", "false", "product_failure", "product_failure", False),
                ("failure", "failure", "true", "product_failure", "product_failure", False),
                ("success", "failure", "true", "product_failure", "", False),
                ("success", "skipped", "true", "product_failure", "product_failure", False),
                ("success", "success", "false", "pass", "pass", True),
            ):
                with self.subTest(workflow=workflow.name, product=product, bootstrap=bootstrap, enforced=enforced):
                    e = dict(os.environ, INFRASTRUCTURE=infra, PRODUCT=product,
                             BOOTSTRAP=bootstrap, VERDICT=verdict, ENFORCED=enforced)
                    result = subprocess.run(["bash", "-ec", step], env=e,
                                            stdout=subprocess.DEVNULL, check=False)
                    self.assertEqual(result.returncode == 0, allowed)
