"""Guard the release workflow's credential boundary."""

from pathlib import Path
import unittest

import yaml


ROOT = Path(__file__).resolve().parents[1]


class ReleaseWorkflowTests(unittest.TestCase):
    def test_release_identity_requires_the_release_environment_and_main(self) -> None:
        path = ROOT / ".github/workflows/prepare-release.yml"
        workflow = yaml.load(path.read_text(), Loader=yaml.BaseLoader)
        for job in workflow["jobs"].values():
            identity_steps = [
                step for step in job["steps"]
                if step.get("uses", "").startswith("actions/create-github-app-token@")
            ]
            self.assertTrue(identity_steps)
            self.assertEqual(job["environment"], "marketplace-release")
            self.assertEqual(job["if"], "github.ref == 'refs/heads/main'")
            self.assertEqual(
                identity_steps[0]["with"]["private-key"],
                "${{ secrets.RELEASE_APP_PRIVATE_KEY }}",
            )

    def test_pull_request_checks_do_not_use_the_release_environment(self) -> None:
        path = ROOT / ".github/workflows/validate.yml"
        workflow = yaml.load(path.read_text(), Loader=yaml.BaseLoader)
        self.assertIn("pull_request", workflow["on"])
        for job in workflow["jobs"].values():
            self.assertNotIn("environment", job)
        self.assertNotIn("RELEASE_APP_PRIVATE_KEY", path.read_text())
