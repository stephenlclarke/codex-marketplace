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
            self.assertEqual(job["if"], "github.ref == 'refs/heads/main' && github.actor == 'stephenlclarke'")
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

    def test_first_release_push_creates_a_branch_from_a_detached_commit(self) -> None:
        """Exercise the actual publisher refspec against an empty remote."""
        import subprocess
        import tempfile

        script = (ROOT / "scripts/publish_marketplace_release.sh").read_text()
        push = next(line for line in script.splitlines() if line.startswith("git push "))
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            remote, source = root / "remote.git", root / "source"
            source.mkdir()

            def git(*arguments: str) -> str:
                return subprocess.check_output(
                    ["git", *arguments], cwd=source, text=True, stderr=subprocess.STDOUT,
                )

            git("init", "--bare", str(remote))
            git("init", "-b", "main")
            git("-c", "user.name=Test", "-c", "user.email=test@example.test", "commit", "--allow-empty", "-m", "chore: seed release")
            git("checkout", "--detach")
            git("remote", "add", "origin", str(remote))
            subprocess.run(["bash", "-euc", push], cwd=source, check=True, capture_output=True)
            self.assertIn("refs/heads/release", git("ls-remote", "--heads", "origin"))

    def test_deployment_requires_the_owner_as_publisher(self) -> None:
        workflow = yaml.load((ROOT / ".github/workflows/deploy.yml").read_text(), Loader=yaml.BaseLoader)
        condition = workflow["jobs"]["deploy"]["if"]
        self.assertIn("github.ref == 'refs/heads/main'", condition)
        self.assertIn("github.actor == 'stephenlclarke'", condition)
        self.assertIn("github.event.workflow_run.actor.login == 'stephenlclarke'", condition)
        self.assertNotIn("pull_request_target", workflow["on"])
