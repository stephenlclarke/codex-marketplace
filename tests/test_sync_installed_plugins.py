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

import sync_installed_plugins as sync  # noqa: E402


def installed_entry(
    name: str,
    version: str,
    *,
    enabled: bool = True,
    marketplace: str = sync.MARKETPLACE,
) -> dict[str, object]:
    return {
        "pluginId": f"{name}@{marketplace}",
        "name": name,
        "marketplaceName": marketplace,
        "version": version,
        "installed": True,
        "enabled": enabled,
    }


class PublishedPluginTests(unittest.TestCase):
    def fixture(self) -> tuple[tempfile.TemporaryDirectory[str], Path]:
        temporary = tempfile.TemporaryDirectory()
        root = Path(temporary.name)
        marketplace = root / ".agents/plugins"
        marketplace.mkdir(parents=True)
        (root / "plugins/weather").mkdir(parents=True)
        (marketplace / "marketplace.json").write_text(
            json.dumps(
                {
                    "name": sync.MARKETPLACE,
                    "plugins": [{"name": "weather"}],
                }
            ),
            encoding="utf-8",
        )
        (root / "plugins/weather/plugin.json").write_text(
            json.dumps({"name": "weather", "version": "1.2.0"}),
            encoding="utf-8",
        )
        (marketplace / "deprecations.json").write_text(
            json.dumps(
                {
                    "marketplace": sync.MARKETPLACE,
                    "plugins": [
                        {
                            "name": "retired",
                            "lastVersion": "2.0.0",
                            "lastTag": "skill/retired/v2.0.0",
                        }
                    ],
                }
            ),
            encoding="utf-8",
        )
        return temporary, root

    def test_loads_active_and_retired_plugins(self) -> None:
        temporary, root = self.fixture()
        with temporary:
            active, retired = sync.published_plugins(root)
        self.assertEqual(active, {"weather": "1.2.0"})
        self.assertEqual(retired, {"retired": "2.0.0"})

    def test_rejects_invalid_marketplace_and_manifest_data(self) -> None:
        cases = (
            ("marketplace", {"name": "other", "plugins": []}, "not the"),
            ("marketplace", {"name": sync.MARKETPLACE, "plugins": {}}, "missing plugins"),
            (
                "marketplace",
                {"name": sync.MARKETPLACE, "plugins": ["weather"]},
                "invalid plugin",
            ),
            (
                "marketplace",
                {"name": sync.MARKETPLACE, "plugins": [{"name": "Invalid"}]},
                "invalid plugin name",
            ),
            ("manifest", {"name": "other", "version": "1.0.0"}, "name does not match"),
            ("manifest", {"name": "weather", "version": "bad"}, "invalid semantic"),
        )
        for target, value, message in cases:
            with self.subTest(message=message):
                temporary, root = self.fixture()
                with temporary:
                    path = (
                        root / ".agents/plugins/marketplace.json"
                        if target == "marketplace"
                        else root / "plugins/weather/plugin.json"
                    )
                    path.write_text(json.dumps(value), encoding="utf-8")
                    with self.assertRaisesRegex(ValueError, message):
                        sync.published_plugins(root)

    def test_rejects_duplicate_and_invalid_retirement_records(self) -> None:
        cases = (
            ({"marketplace": "other", "plugins": []}, "wrong marketplace"),
            ({"marketplace": sync.MARKETPLACE, "plugins": {}}, "missing plugins"),
            (
                {"marketplace": sync.MARKETPLACE, "plugins": ["retired"]},
                "invalid plugin",
            ),
            (
                {
                    "marketplace": sync.MARKETPLACE,
                    "plugins": [
                        {
                            "name": "retired",
                            "lastVersion": "bad",
                            "lastTag": "skill/retired/vbad",
                        }
                    ],
                },
                "invalid semantic",
            ),
            (
                {
                    "marketplace": sync.MARKETPLACE,
                    "plugins": [
                        {
                            "name": "weather",
                            "lastVersion": "1.2.0",
                            "lastTag": "skill/weather/v1.2.0",
                        }
                    ],
                },
                "active plugin is marked",
            ),
            (
                {
                    "marketplace": sync.MARKETPLACE,
                    "plugins": [
                        {
                            "name": "retired",
                            "lastVersion": "2.0.0",
                            "lastTag": "skill/retired/v2.0.0",
                        },
                        {
                            "name": "retired",
                            "lastVersion": "2.0.0",
                            "lastTag": "skill/retired/v2.0.0",
                        },
                    ],
                },
                "duplicate plugin",
            ),
        )
        for value, message in cases:
            with self.subTest(message=message):
                temporary, root = self.fixture()
                with temporary:
                    (root / ".agents/plugins/deprecations.json").write_text(
                        json.dumps(value), encoding="utf-8"
                    )
                    with self.assertRaisesRegex(ValueError, message):
                        sync.published_plugins(root)


class PlanningTests(unittest.TestCase):
    def test_content_drift_compares_files_and_ignores_python_cache(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            published = root / "published"
            cached = root / "cached"
            published.mkdir()
            cached.mkdir()
            (published / "SKILL.md").write_text("weather\n", encoding="utf-8")
            (cached / "SKILL.md").write_text("weather\n", encoding="utf-8")
            generated = cached / "scripts/__pycache__"
            generated.mkdir(parents=True)
            (generated / "weather.pyc").write_bytes(b"generated")
            self.assertIsNone(sync.content_drift_reason(published, cached))

            (published / "helper.pyc").write_bytes(b"published")
            (cached / "helper.pyc").write_bytes(b"cached")
            self.assertIn("changed: helper.pyc", sync.content_drift_reason(published, cached))
            (cached / "helper.pyc").write_bytes(b"published")
            self.assertIsNone(sync.content_drift_reason(published, cached))

            published_skill = published / "SKILL.md"
            cached_skill = cached / "SKILL.md"
            cached_skill.chmod(cached_skill.stat().st_mode | 0o100)
            self.assertIn("changed: SKILL.md", sync.content_drift_reason(published, cached))
            cached_skill.chmod(published_skill.stat().st_mode)
            self.assertIsNone(sync.content_drift_reason(published, cached))

            cached_skill.write_text("changed\n", encoding="utf-8")
            self.assertIn("changed: SKILL.md", sync.content_drift_reason(published, cached))
            cached_skill.write_text("weather\n", encoding="utf-8")
            (cached / "unexpected.txt").write_text("extra\n", encoding="utf-8")
            self.assertIn(
                "unexpected: unexpected.txt",
                sync.content_drift_reason(published, cached),
            )
            (cached / "unexpected.txt").unlink()
            cached_skill.unlink()
            self.assertIn("missing: SKILL.md", sync.content_drift_reason(published, cached))

    def test_content_drift_rejects_symbolic_links(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            published = root / "published"
            cached = root / "cached"
            published.mkdir()
            cached.mkdir()
            target = root / "outside.txt"
            target.write_text("outside\n", encoding="utf-8")
            (cached / "linked.txt").symlink_to(target)
            with self.assertRaisesRegex(ValueError, "symbolic link"):
                sync.content_drift_reason(published, cached)

    def test_installed_plugins_filters_other_marketplaces(self) -> None:
        payload = {
            "installed": [
                installed_entry("weather", "1.0.0"),
                installed_entry("other", "1.0.0", marketplace="another-marketplace"),
            ]
        }
        self.assertEqual(set(sync.installed_plugins(payload)), {"weather"})

    def test_installed_plugins_rejects_invalid_cli_data(self) -> None:
        cases = (
            ({}, "missing installed"),
            ({"installed": ["bad"]}, "invalid installed entry"),
            ({"installed": [installed_entry("Invalid", "1.0.0")]}, "invalid name"),
            (
                {
                    "installed": [
                        installed_entry("weather", "1.0.0"),
                        installed_entry("weather", "1.0.0"),
                    ]
                },
                "duplicate installed",
            ),
            (
                {"installed": [{**installed_entry("weather", "1.0.0"), "installed": False}]},
                "installed=true",
            ),
            ({"installed": [installed_entry("weather", "bad")]}, "invalid semantic"),
            (
                {"installed": [{**installed_entry("weather", "1.0.0"), "enabled": None}]},
                "no enabled state",
            ),
        )
        for payload, message in cases:
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                sync.installed_plugins(payload)

    def test_plan_covers_safe_actions_without_automatic_install(self) -> None:
        active = {
            "current": "1.0.0",
            "drift": "1.0.0",
            "newer": "1.0.0",
            "upgrade": "1.1.0",
            "disabled": "1.1.0",
            "selected": "1.0.0",
            "not-selected": "1.0.0",
        }
        retired = {"retired": "2.0.0"}
        installed = {
            "current": installed_entry("current", "1.0.0"),
            "drift": {
                **installed_entry("drift", "1.0.0"),
                "contentDrift": True,
                "contentDriftReason": "changed: SKILL.md",
            },
            "newer": installed_entry("newer", "2.0.0"),
            "upgrade": installed_entry("upgrade", "1.0.0"),
            "disabled": installed_entry("disabled", "1.0.0", enabled=False),
            "retired": installed_entry("retired", "2.0.0"),
            "unknown": installed_entry("unknown", "1.0.0"),
        }
        plan = sync.build_plan(active, retired, installed, ["selected"])
        actions = {item.name: item.action for item in plan}
        self.assertEqual(
            actions,
            {
                "current": "Current",
                "disabled": "Review",
                "drift": "RefreshCache",
                "newer": "InstalledNewer",
                "retired": "RemoveDeprecated",
                "selected": "Install",
                "unknown": "Review",
                "upgrade": "Upgrade",
            },
        )
        self.assertNotIn("not-selected", actions)

    def test_inventory_marks_equal_version_content_drift(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            published = root / "marketplace/plugins/weather"
            cached = (
                root
                / "codex/plugins/cache"
                / sync.MARKETPLACE
                / "weather/1.0.0"
            )
            published.mkdir(parents=True)
            cached.mkdir(parents=True)
            manifest = json.dumps({"name": "weather", "version": "1.0.0"})
            (published / "plugin.json").write_text(manifest, encoding="utf-8")
            (cached / "plugin.json").write_text(manifest, encoding="utf-8")
            payload = {"installed": [installed_entry("weather", "1.0.0")]}

            inventory = sync.plugin_inventory(
                payload,
                root / "codex",
                root / "marketplace",
                {"weather": "1.0.0"},
            )
            self.assertFalse(inventory["weather"]["contentDrift"])

            (cached / "plugin.json").write_text(
                json.dumps({"name": "weather", "version": "changed"}),
                encoding="utf-8",
            )
            inventory = sync.plugin_inventory(
                payload,
                root / "codex",
                root / "marketplace",
                {"weather": "1.0.0"},
            )
            self.assertTrue(inventory["weather"]["contentDrift"])
            self.assertIn("changed: plugin.json", inventory["weather"]["contentDriftReason"])

    def test_inventory_marks_a_missing_equal_version_cache_as_drift(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            published = root / "marketplace/plugins/weather"
            published.mkdir(parents=True)
            (published / "plugin.json").write_text(
                json.dumps({"name": "weather", "version": "1.0.0"}),
                encoding="utf-8",
            )
            inventory = sync.plugin_inventory(
                {"installed": [installed_entry("weather", "1.0.0")]},
                root / "codex",
                root / "marketplace",
                {"weather": "1.0.0"},
            )
            self.assertTrue(inventory["weather"]["contentDrift"])
            self.assertIn("cache is missing", inventory["weather"]["contentDriftReason"])

    def test_hidden_retired_cache_requires_review(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            codex_home = Path(directory)
            plugin = (
                codex_home
                / "plugins/cache"
                / sync.MARKETPLACE
                / "retired"
                / "2.0.0"
            )
            plugin.mkdir(parents=True)
            (plugin / "plugin.json").write_text(
                json.dumps({"name": "retired", "version": "2.0.0"}),
                encoding="utf-8",
            )
            inventory = sync.plugin_inventory({"installed": []}, codex_home)
        self.assertTrue(inventory["retired"]["cachedOnly"])
        plan = sync.build_plan({}, {"retired": "2.0.0"}, inventory, [])
        self.assertEqual(plan[0].action, "Review")
        self.assertIn("enabled state is unknown", plan[0].reason)

    def test_disabled_retired_plugin_requires_review(self) -> None:
        installed = {
            "retired": installed_entry("retired", "2.0.0", enabled=False),
        }
        plan = sync.build_plan({}, {"retired": "2.0.0"}, installed, [])
        self.assertEqual(plan[0].action, "Review")
        self.assertIn("disabled", plan[0].reason)

    def test_newer_retired_plugin_requires_review(self) -> None:
        installed = {
            "retired": installed_entry("retired", "3.0.0"),
        }
        plan = sync.build_plan({}, {"retired": "2.0.0"}, installed, [])
        self.assertEqual(plan[0].action, "Review")
        self.assertIn("newer than retirement record 2.0.0", plan[0].reason)

    def test_active_cache_entry_hidden_by_cli_requires_review(self) -> None:
        installed = {
            "weather": {
                "name": "weather",
                "version": "1.0.0",
                "enabled": None,
                "cachedOnly": True,
            }
        }
        plan = sync.build_plan({"weather": "1.0.0"}, {}, installed, [])
        self.assertEqual(plan[0].action, "Review")

    def test_plan_rejects_invalid_unknown_or_retired_requests(self) -> None:
        for requested, message in (
            (["Invalid"], "invalid"),
            (["missing"], "not published"),
            (["retired"], "retired"),
        ):
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                sync.build_plan({"weather": "1.0.0"}, {"retired": "1.0.0"}, {}, requested)


class ApplyAndCommandTests(unittest.TestCase):
    def test_apply_runs_changes_and_verifies_supported_states(self) -> None:
        plan = [
            sync.SyncItem("current", "Current", "1.0.0", "1.0.0", "current"),
            sync.SyncItem("upgrade", "Upgrade", "1.0.0", "1.1.0", "upgrade"),
            sync.SyncItem("drift", "RefreshCache", "1.0.0", "1.0.0", "drift"),
            sync.SyncItem("install", "Install", None, "1.0.0", "selected"),
            sync.SyncItem("retired", "RemoveDeprecated", "2.0.0", None, "retired"),
            sync.SyncItem("newer", "InstalledNewer", "3.0.0", "2.0.0", "newer"),
        ]
        runner = mock.Mock(return_value={})
        sync.apply_plan(plan, runner)
        self.assertEqual(
            runner.call_args_list,
            [
                mock.call("add", f"upgrade@{sync.MARKETPLACE}"),
                mock.call("add", f"drift@{sync.MARKETPLACE}"),
                mock.call("add", f"install@{sync.MARKETPLACE}"),
                mock.call("remove", f"retired@{sync.MARKETPLACE}"),
            ],
        )
        sync.verify_plan(
            plan,
            {
                "current": installed_entry("current", "1.0.0"),
                "upgrade": installed_entry("upgrade", "1.1.0"),
                "drift": {
                    **installed_entry("drift", "1.0.0"),
                    "contentDrift": False,
                },
                "install": installed_entry("install", "1.0.0"),
                "newer": installed_entry("newer", "3.0.0"),
            },
        )

    def test_failed_upgrade_never_removes_the_working_version(self) -> None:
        runner = mock.Mock(side_effect=ValueError("failed"))
        plan = [
            sync.SyncItem("weather", "Upgrade", "1.0.0", "1.1.0", "upgrade"),
        ]
        with self.assertRaisesRegex(ValueError, "failed twice"):
            sync.apply_plan(plan, runner)
        self.assertEqual(
            runner.call_args_list,
            [
                mock.call("add", f"weather@{sync.MARKETPLACE}"),
                mock.call("add", f"weather@{sync.MARKETPLACE}"),
            ],
        )

    def test_apply_stops_before_changes_when_review_is_required(self) -> None:
        runner = mock.Mock()
        plan = [sync.SyncItem("weather", "Review", "1.0.0", "1.1.0", "disabled")]
        with self.assertRaisesRegex(ValueError, "manual review"):
            sync.apply_plan(plan, runner)
        runner.assert_not_called()

    def test_install_retries_once_and_reports_second_failure(self) -> None:
        runner = mock.Mock(side_effect=[ValueError("first"), {}])
        sync.install_with_retry(runner, "weather@marketplace")
        self.assertEqual(runner.call_count, 2)
        runner = mock.Mock(side_effect=ValueError("failed"))
        with self.assertRaisesRegex(ValueError, "failed twice"):
            sync.install_with_retry(runner, "weather@marketplace")
        self.assertEqual(runner.call_count, 2)

    def test_verify_detects_failed_changes(self) -> None:
        scenarios = (
            (
                sync.SyncItem("retired", "RemoveDeprecated", "1.0.0", None, ""),
                [installed_entry("retired", "1.0.0")],
                "remains installed",
            ),
            (
                sync.SyncItem("weather", "Upgrade", "1.0.0", "1.1.0", ""),
                [installed_entry("weather", "1.0.0")],
                "did not reach",
            ),
            (
                sync.SyncItem("weather", "Current", "1.0.0", "1.0.0", ""),
                [installed_entry("weather", "1.0.0", enabled=False)],
                "not enabled",
            ),
            (
                sync.SyncItem("weather", "RefreshCache", "1.0.0", "1.0.0", ""),
                [
                    {
                        **installed_entry("weather", "1.0.0"),
                        "contentDrift": True,
                    }
                ],
                "still differs",
            ),
            (
                sync.SyncItem("weather", "InstalledNewer", "2.0.0", "1.0.0", ""),
                [],
                "changed unexpectedly",
            ),
        )
        for item, installed, message in scenarios:
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                sync.verify_plan(
                    [item],
                    {entry["name"]: entry for entry in installed},
                )

    def test_run_codex_parses_json_and_reports_failures(self) -> None:
        codex_home = Path("/tmp/test-codex-home")
        with mock.patch.object(
            subprocess,
            "run",
            return_value=SimpleNamespace(returncode=0, stdout='{"installed": []}', stderr=""),
        ) as run:
            self.assertEqual(sync.run_codex("codex", codex_home, "list"), {"installed": []})
            self.assertEqual(run.call_args.args[0], ["codex", "plugin", "list", "--json"])
            self.assertEqual(run.call_args.kwargs["env"]["CODEX_HOME"], str(codex_home))
            self.assertTrue(run.call_args.kwargs["capture_output"])
            self.assertTrue(run.call_args.kwargs["text"])
            self.assertFalse(run.call_args.kwargs["check"])
        for result, message in (
            (SimpleNamespace(returncode=1, stdout="", stderr="failed"), "failed"),
            (SimpleNamespace(returncode=0, stdout="not json", stderr=""), "invalid JSON"),
        ):
            with (
                self.subTest(message=message),
                mock.patch.object(subprocess, "run", return_value=result),
                self.assertRaisesRegex(ValueError, message),
            ):
                sync.run_codex("codex", codex_home, "list")

    def test_print_plan_supports_text_and_json(self) -> None:
        item = sync.SyncItem("weather", "Current", "1.0.0", "1.0.0", "current")
        with mock.patch("builtins.print") as output:
            sync.print_plan([], False, False)
            sync.print_plan([item], True, False)
            sync.print_plan([item], False, True)
        rendered = "\n".join(str(call) for call in output.call_args_list)
        self.assertIn("No Community marketplace", rendered)
        self.assertIn("Synchronisation complete", rendered)
        self.assertIn('"marketplace": "codex-marketplace"', rendered)

    def test_main_applies_and_verifies_a_requested_install(self) -> None:
        codex_home = Path("/tmp/test-codex-home")
        initial = {"installed": []}
        final = {"installed": [installed_entry("weather", "1.0.0")]}
        with (
            mock.patch.object(
                sys,
                "argv",
                [
                    "sync_installed_plugins.py",
                    "--install",
                    "weather",
                    "--codex-home",
                    str(codex_home),
                    "--apply",
                    "--json",
                ],
            ),
            mock.patch.object(
                sync,
                "published_plugins",
                return_value=({"weather": "1.0.0"}, {}),
            ),
            mock.patch.object(
                sync,
                "plugin_inventory",
                side_effect=[{}, {"weather": installed_entry("weather", "1.0.0")}],
            ),
            mock.patch.object(sync, "run_codex", side_effect=[initial, {}, final]) as run,
        ):
            self.assertEqual(sync.main(), 0)
        self.assertEqual(run.call_count, 3)
        self.assertTrue(all(call.args[1] == codex_home.resolve() for call in run.call_args_list))

        with (
            mock.patch.object(sys, "argv", ["sync_installed_plugins.py"]),
            mock.patch.object(sync, "published_plugins", side_effect=OSError("missing")),
        ):
            self.assertEqual(sync.main(), 1)


if __name__ == "__main__":
    unittest.main()
