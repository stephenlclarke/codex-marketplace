from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock


ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

import candidate_check  # noqa: E402
import install_smoke_test  # noqa: E402


class CandidateCheckTests(unittest.TestCase):
    def test_copy_ignore_rules_preserve_skill_payloads(self) -> None:
        root = Path("/tmp/marketplace-test-root")
        plugins = root / "plugins"
        with (
            mock.patch.object(candidate_check, "ROOT", root),
            mock.patch.object(candidate_check, "PLUGINS_ROOT", plugins),
        ):
            self.assertEqual(candidate_check.ignored(str(root), [".git", "README.md"]), {".git"})
            self.assertEqual(
                candidate_check.ignored(
                    str(plugins / "weather/skills/weather"), ["__pycache__", "script.py"]
                ),
                set(),
            )
            self.assertEqual(
                candidate_check.ignored(str(plugins / "weather"), ["__pycache__"]),
                {"__pycache__"},
            )

    def test_run_reports_command_failures(self) -> None:
        result = subprocess.CompletedProcess([], 1, "out", "error")
        with (
            mock.patch.object(candidate_check.subprocess, "run", return_value=result),
            self.assertRaisesRegex(ValueError, "outerror"),
        ):
            candidate_check.run(ROOT, "false")

    def test_main_orchestrates_candidate_checks_and_reports_failures(self) -> None:
        skill = SimpleNamespace()
        with (
            mock.patch.object(candidate_check, "discover_skills", return_value={"weather": skill}),
            mock.patch.object(candidate_check.shutil, "copytree"),
            mock.patch.object(candidate_check, "run") as run,
            mock.patch.object(sys, "argv", ["candidate_check.py", "--codex", "codex"]),
        ):
            self.assertEqual(candidate_check.main(), 0)
            self.assertEqual(run.call_count, 4)

        with (
            mock.patch.object(candidate_check, "discover_skills", side_effect=ValueError("bad")),
            mock.patch.object(sys, "argv", ["candidate_check.py"]),
        ):
            self.assertEqual(candidate_check.main(), 1)


class InstallSmokeTests(unittest.TestCase):
    def test_run_rejects_command_failure_and_invalid_json(self) -> None:
        environment: dict[str, str] = {}
        failures = (
            (subprocess.CompletedProcess([], 1, "out", "error"), "failed"),
            (subprocess.CompletedProcess([], 0, "not-json", ""), "invalid JSON"),
        )
        for result, message in failures:
            with self.subTest(message=message), mock.patch.object(
                install_smoke_test.subprocess, "run", return_value=result
            ), self.assertRaisesRegex(ValueError, message):
                install_smoke_test.run("codex", ROOT, environment, "list")

    def test_output_and_marketplace_shapes_are_validated(self) -> None:
        with self.assertRaisesRegex(ValueError, "missing installed"):
            install_smoke_test.entries({}, "installed")
        self.assertEqual(
            install_smoke_test.entries({"installed": [{"pluginId": "one"}, "bad"]}, "installed"),
            [{"pluginId": "one"}],
        )

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / ".agents/plugins/marketplace.json"
            path.parent.mkdir(parents=True)
            path.write_text(json.dumps({"plugins": [{"name": 1}]}), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "invalid plugin name"):
                install_smoke_test.marketplace_plugin_ids(root)

    def test_main_reports_marketplace_errors(self) -> None:
        with (
            mock.patch.object(
                install_smoke_test,
                "marketplace_plugin_ids",
                side_effect=ValueError("broken marketplace"),
            ),
            mock.patch.object(sys, "argv", ["install_smoke_test.py"]),
        ):
            self.assertEqual(install_smoke_test.main(), 1)

    def test_synchroniser_plan_is_checked(self) -> None:
        environment: dict[str, str] = {}
        successful = subprocess.CompletedProcess(
            [],
            0,
            json.dumps(
                {
                    "plugins": [
                        {"name": "weather", "action": "Current"},
                    ]
                }
            ),
            "",
        )
        with mock.patch.object(
            install_smoke_test.subprocess,
            "run",
            return_value=successful,
        ) as run:
            install_smoke_test.run_synchroniser("codex", ROOT, environment, "weather")
        self.assertNotIn("--apply", run.call_args.args[0])

        refreshed = subprocess.CompletedProcess(
            [],
            0,
            json.dumps(
                {
                    "plugins": [
                        {"name": "weather", "action": "RefreshCache"},
                    ]
                }
            ),
            "",
        )
        with mock.patch.object(
            install_smoke_test.subprocess,
            "run",
            return_value=refreshed,
        ) as run:
            install_smoke_test.run_synchroniser(
                "codex",
                ROOT,
                environment,
                "weather",
                expected_action="RefreshCache",
                apply=True,
            )
        self.assertIn("--apply", run.call_args.args[0])

        failures = (
            (subprocess.CompletedProcess([], 1, "", "failed"), "plan failed"),
            (subprocess.CompletedProcess([], 0, "not json", ""), "invalid JSON"),
            (
                subprocess.CompletedProcess(
                    [], 0, json.dumps({"plugins": [{"name": "other"}]}), ""
                ),
                "did not recognise",
            ),
        )
        for result, message in failures:
            with (
                self.subTest(message=message),
                mock.patch.object(install_smoke_test.subprocess, "run", return_value=result),
                self.assertRaisesRegex(ValueError, message),
            ):
                install_smoke_test.run_synchroniser(
                    "codex", ROOT, environment, "weather"
                )

    def test_content_drift_smoke_changes_and_repairs_the_cache(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            codex_home = root / "codex"
            installed_path = (
                codex_home
                / "plugins/cache"
                / install_smoke_test.MARKETPLACE
                / "weather/1.0.0"
            )
            installed_path.mkdir(parents=True)
            manifest = installed_path / "plugin.json"
            manifest.write_text('{"name":"weather"}\n', encoding="utf-8")
            environment = {"CODEX_HOME": str(codex_home)}
            with mock.patch.object(
                install_smoke_test,
                "run_synchroniser",
            ) as synchroniser:
                install_smoke_test.exercise_content_drift(
                    {"installedPath": str(installed_path)},
                    environment,
                    "codex",
                    root,
                    "weather",
                )
            self.assertEqual(manifest.read_text(encoding="utf-8").count("\n"), 2)
            self.assertEqual(
                synchroniser.call_args_list,
                [
                    mock.call(
                        "codex",
                        root,
                        environment,
                        "weather",
                        expected_action="RefreshCache",
                        apply=True,
                    ),
                    mock.call("codex", root, environment, "weather"),
                    mock.call(
                        "codex",
                        root,
                        environment,
                        "weather",
                        expected_action="RefreshCache",
                        apply=True,
                    ),
                    mock.call("codex", root, environment, "weather"),
                ],
            )


if __name__ == "__main__":
    unittest.main()
