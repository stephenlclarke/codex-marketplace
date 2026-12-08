"""Keep owner App setup account-bound and key material out of process arguments."""

import json
import io
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))

import configure_submissions


class SubmissionSetupTests(unittest.TestCase):
    def test_cli_requires_complete_inputs_and_reports_results_without_key_material(self) -> None:
        arguments = ["configure_submissions.py", "--app-id", "12", "--installation-id", "34", "--private-key", "/secure/app.pem"]
        with (
            mock.patch.object(sys, "argv", arguments),
            mock.patch.object(configure_submissions, "store") as store,
            mock.patch("sys.stdout", new_callable=io.StringIO) as output,
        ):
            configure_submissions.main()
            store.assert_called_once_with(12, 34, Path("/secure/app.pem"))
            self.assertIn("Stored", output.getvalue())
        with (
            mock.patch.object(sys, "argv", arguments),
            mock.patch.object(configure_submissions, "store", side_effect=ValueError("Invalid configuration")),
            mock.patch("sys.stderr", new_callable=io.StringIO),
            self.assertRaises(SystemExit) as error,
        ):
            configure_submissions.main()
        self.assertEqual(error.exception.code, 1)
        with (
            mock.patch.object(sys, "argv", ["configure_submissions.py"]),
            mock.patch.dict(configure_submissions.os.environ, {}, clear=True),
            mock.patch("sys.stderr", new_callable=io.StringIO),
            self.assertRaises(SystemExit) as error,
        ):
            configure_submissions.main()
        self.assertEqual(error.exception.code, 2)

    def test_store_uses_one_private_temporary_file_and_checks_the_account(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            key = Path(directory) / "app.pem"
            key.write_text("ephemeral test material " * 10)
            key.chmod(0o600)
            calls = []

            def run(arguments: list[str], **kwargs: object) -> subprocess.CompletedProcess:
                calls.append(arguments)
                if arguments[:3] == ["aws", "ssm", "put-parameter"]:
                    source = Path(arguments[arguments.index("--value") + 1].removeprefix("file://"))
                    self.assertEqual(source.stat().st_mode & 0o777, 0o600)
                    value = json.loads(source.read_text())
                    self.assertEqual(value["private_key"], key.read_text())
                    self.assertEqual(value["app_id"], 12)
                    self.assertEqual(value["installation_id"], 34)
                    self.assertNotIn(key.read_text(), " ".join(arguments))
                return subprocess.CompletedProcess(arguments, 0, "426770175389\n", "")

            with mock.patch.object(configure_submissions.subprocess, "run", side_effect=run):
                configure_submissions.store(12, 34, key)
            self.assertEqual(len(calls), 3)
            self.assertIn("SecureString", calls[-1])
            self.assertIn("/personal-marketplace/github-app", calls[-1])

    def test_invalid_files_and_ids_never_send_credentials(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            key = Path(directory) / "key"
            key.write_text("example test material " * 10)
            with mock.patch.object(configure_submissions.subprocess, "run") as run:
                for app_id, installation_id in [(0, 2), (1, 0), (-1, 2)]:
                    with self.assertRaises(ValueError):
                        configure_submissions.store(app_id, installation_id, key)
                key.chmod(0o644)
                with self.assertRaises(ValueError):
                    configure_submissions.store(1, 2, key)
                key.chmod(0o600)
                link = Path(directory) / "link"
                link.symlink_to(key)
                with self.assertRaises(ValueError):
                    configure_submissions.store(1, 2, link)
                key.write_text("too short")
                with self.assertRaises(ValueError):
                    configure_submissions.store(1, 2, key)
                run.assert_not_called()

    def test_failed_validation_wrong_account_and_rejected_storage_fail_closed(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            key = Path(directory) / "key"
            key.write_text("example test material " * 10)
            key.chmod(0o600)
            ok = subprocess.CompletedProcess([], 0, "426770175389\n", "")
            failed = subprocess.CompletedProcess([], 1, "", "sensitive error omitted")
            wrong = subprocess.CompletedProcess([], 0, "000000000000\n", "")
            for results in [[failed], [ok, wrong], [ok, failed], [ok, ok, failed]]:
                with mock.patch.object(configure_submissions.subprocess, "run", side_effect=results):
                    with self.assertRaises(ValueError) as error:
                        configure_submissions.store(1, 2, key)
                    self.assertNotIn("sensitive error", str(error.exception))
            key.write_text("example test material " * 200)
            with mock.patch.object(configure_submissions.subprocess, "run", side_effect=[ok, ok]):
                with self.assertRaises(ValueError):
                    configure_submissions.store(1, 2, key)
