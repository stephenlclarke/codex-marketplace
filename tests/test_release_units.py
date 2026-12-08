from __future__ import annotations

import copy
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

import check_conventional_commits  # noqa: E402
import conventional_commits  # noqa: E402
import create_skill_tags  # noqa: E402
import native_marketplace  # noqa: E402
import new_skill  # noqa: E402
import prepare_release  # noqa: E402
import release_marker  # noqa: E402
import skill_policy  # noqa: E402
import skill_versions  # noqa: E402
import validate as marketplace_validate  # noqa: E402
import validate_plugin_contract  # noqa: E402


def completed(returncode: int = 0, stdout: str = "", stderr: str = "") -> SimpleNamespace:
    return SimpleNamespace(returncode=returncode, stdout=stdout, stderr=stderr)


class ReleaseMarkerTests(unittest.TestCase):
    def test_latest_marker_finds_first_tagged_commit(self) -> None:
        responses = [
            completed(stdout="new\nold\n"),
            completed(),
            completed(stdout="marketplace-release/source\n"),
        ]
        with mock.patch.object(release_marker, "git", side_effect=responses):
            self.assertEqual(release_marker.latest_marker(), "old")

    def test_latest_marker_reports_git_failures(self) -> None:
        with mock.patch.object(release_marker, "git", return_value=completed(1, stderr="history")):
            with self.assertRaisesRegex(ValueError, "history"):
                release_marker.latest_marker()

    def test_latest_source_reads_and_validates_the_marker(self) -> None:
        with (
            mock.patch.object(release_marker, "latest_marker", return_value="release"),
            mock.patch.object(
                release_marker,
                "git",
                side_effect=[
                    completed(stdout="marketplace-release/source\n"),
                    completed(stdout="source\n"),
                ],
            ),
        ):
            self.assertEqual(release_marker.latest_source("origin/release"), "source")

        with (
            mock.patch.object(release_marker, "latest_marker", return_value="release"),
            mock.patch.object(release_marker, "git", return_value=completed(stdout="")),
            self.assertRaisesRegex(ValueError, "exactly one release marker"),
        ):
            release_marker.latest_source()

        responses = [completed(stdout="commit\n"), completed(1, stderr="tags")]
        with mock.patch.object(release_marker, "git", side_effect=responses):
            with self.assertRaisesRegex(ValueError, "tags"):
                release_marker.latest_marker()

    def test_create_marker_handles_existing_and_new_tags(self) -> None:
        with mock.patch.object(
            release_marker,
            "git",
            side_effect=[completed(stdout="source\n"), completed(1), completed()],
        ):
            self.assertEqual(
                release_marker.create_marker("source"),
                "marketplace-release/source",
            )

        with mock.patch.object(
            release_marker,
            "git",
            side_effect=[
                completed(stdout="source\n"),
                completed(stdout="tag\n"),
                completed(stdout="head\n"),
                completed(stdout="head\n"),
            ],
        ):
            self.assertEqual(
                release_marker.create_marker("source"),
                "marketplace-release/source",
            )

    def test_create_marker_rejects_invalid_or_conflicting_state(self) -> None:
        with mock.patch.object(release_marker, "git", return_value=completed(1, stderr="missing")):
            with self.assertRaisesRegex(ValueError, "invalid source commit"):
                release_marker.create_marker("missing")

        with mock.patch.object(
            release_marker,
            "git",
            side_effect=[
                completed(stdout="source\n"),
                completed(stdout="tag\n"),
                completed(stdout="other\n"),
                completed(stdout="head\n"),
            ],
        ):
            with self.assertRaisesRegex(ValueError, "points elsewhere"):
                release_marker.create_marker("source")

        with mock.patch.object(
            release_marker,
            "git",
            side_effect=[
                completed(stdout="source\n"),
                completed(1),
                completed(1, stderr="cannot tag"),
            ],
        ):
            with self.assertRaisesRegex(ValueError, "cannot tag"):
                release_marker.create_marker("source")

    def test_main_reports_marker_failure(self) -> None:
        with (
            mock.patch.object(sys, "argv", ["release_marker.py", "find"]),
            mock.patch.object(release_marker, "latest_marker", side_effect=ValueError("broken")),
        ):
            self.assertEqual(release_marker.main(), 1)


class SkillTagTests(unittest.TestCase):
    def run_main(
        self,
        updated: dict[str, str],
        responses: list[SimpleNamespace],
        output: Path | None = None,
    ) -> int:
        temporary = tempfile.NamedTemporaryFile(mode="w", suffix=".json", delete=False)
        self.addCleanup(Path(temporary.name).unlink, missing_ok=True)
        json.dump({"updated": updated}, temporary)
        temporary.close()
        arguments = ["create_skill_tags.py", temporary.name]
        if output is not None:
            arguments.extend(["--output", str(output)])
        with (
            mock.patch.object(sys, "argv", arguments),
            mock.patch.object(create_skill_tags, "git", side_effect=responses),
        ):
            return create_skill_tags.main()

    def test_existing_tag_at_head_is_recorded(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "tags.txt"
            result = self.run_main(
                {"weather": "1.2.3"},
                [
                    completed(stdout="tag\n"),
                    completed(stdout="head\n"),
                    completed(stdout="head\n"),
                ],
                output,
            )
            self.assertEqual(result, 0)
            self.assertEqual(output.read_text(), "skill/weather/v1.2.3\n")

    def test_conflicting_existing_tag_is_rejected(self) -> None:
        result = self.run_main(
            {"weather": "1.2.3"},
            [
                completed(stdout="tag\n"),
                completed(stdout="other\n"),
                completed(stdout="head\n"),
            ],
        )
        self.assertEqual(result, 1)

    def test_tag_creation_failure_is_rejected(self) -> None:
        result = self.run_main(
            {"weather": "1.2.3"},
            [completed(1), completed(1, stderr="cannot create tag")],
        )
        self.assertEqual(result, 1)


class ReleasePlanningTests(unittest.TestCase):
    def test_bump_covers_release_types(self) -> None:
        self.assertEqual(prepare_release.bump(None, "minor"), "1.0.0")
        self.assertEqual(prepare_release.bump("1.2.3", "major"), "2.0.0")
        self.assertEqual(prepare_release.bump("1.2.3", "minor"), "1.3.0")
        self.assertEqual(prepare_release.bump("1.2.3", "patch"), "1.2.4")
        with self.assertRaisesRegex(ValueError, "requires a feat commit"):
            prepare_release.bump(None, "patch")

    def test_plan_ignores_non_skill_commits(self) -> None:
        with (
            mock.patch.object(prepare_release, "commits_between", return_value=["commit"]),
            mock.patch.object(prepare_release, "changed_skill_ids", return_value=set()),
        ):
            self.assertEqual(prepare_release.plan("base", "head"), {})

    def test_plan_rejects_unusable_release_commits(self) -> None:
        scenarios = [
            (None, {"weather"}, "cannot calculate"),
            (conventional_commits.parse("feat(other): change"), {"weather"}, "does not use scope"),
            (conventional_commits.parse("docs(weather): change"), {"weather"}, "semantic version bump"),
        ]
        for parsed, skill_ids, message in scenarios:
            with self.subTest(message=message):
                with (
                    mock.patch.object(prepare_release, "commits_between", return_value=["commit"]),
                    mock.patch.object(prepare_release, "changed_skill_ids", return_value=skill_ids),
                    mock.patch.object(prepare_release, "commit_message", return_value="ignored"),
                    mock.patch.object(prepare_release, "parse", return_value=parsed),
                ):
                    with self.assertRaisesRegex(ValueError, message):
                        prepare_release.plan("base", "head")

    def test_apply_rejects_incomplete_release_state(self) -> None:
        with mock.patch.object(prepare_release, "discover_skills", return_value={}):
            with self.assertRaisesRegex(ValueError, "requires a breaking change"):
                prepare_release.apply({"retired": "minor"})

        skill = SimpleNamespace()
        with (
            mock.patch.object(prepare_release, "discover_skills", return_value={"new": skill}),
            mock.patch.object(prepare_release, "plugin_version", return_value=None),
            mock.patch.object(prepare_release, "latest_tagged_version", return_value=None),
        ):
            with self.assertRaisesRegex(ValueError, "new skills require one feat commit"):
                prepare_release.apply({})

    def test_tag_only_release_ignores_unpublished_manifest_versions(self) -> None:
        skill = SimpleNamespace()
        with (
            mock.patch.object(prepare_release, "discover_skills", return_value={"weather": skill}),
            mock.patch.object(prepare_release, "plugin_version", return_value="9.9.9") as manifest,
            mock.patch.object(prepare_release, "latest_tagged_version", return_value="1.2.3"),
            mock.patch.object(
                prepare_release,
                "tagged_skill_versions",
                return_value={"weather": "1.2.3", "retired": "2.0.0"},
            ),
            mock.patch.object(prepare_release, "generate_plugins") as generate,
        ):
            updated, removed = prepare_release.apply(
                {"weather": "patch"}, tag_versions_only=True
            )

        self.assertEqual(updated, {"weather": "1.2.4"})
        self.assertEqual(removed, [])
        manifest.assert_not_called()
        generate.assert_called_once_with({"weather": "1.2.4"}, {"retired": "2.0.0"})

    def test_main_rejects_invalid_argument_combinations(self) -> None:
        for arguments, message in (
            (["prepare_release.py", "base", "head", "--bootstrap"], "cannot be combined"),
            (["prepare_release.py"], "provide BASE HEAD"),
        ):
            with self.subTest(message=message):
                with mock.patch.object(sys, "argv", arguments):
                    self.assertEqual(prepare_release.main(), 1)


class NativeDataTests(unittest.TestCase):
    def test_frontmatter_rejects_invalid_shapes(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / "SKILL.md"
            with mock.patch.object(native_marketplace, "ROOT", root):
                cases = (
                    ("---\nname: weather\n", "not closed"),
                    ("---\n- weather\n---\n", "must be a YAML object"),
                    ("---\nname: [\n---\n", "invalid YAML"),
                )
                for contents, message in cases:
                    with self.subTest(message=message):
                        path.write_text(contents, encoding="utf-8")
                        with self.assertRaisesRegex(ValueError, message):
                            native_marketplace.parse_frontmatter(path)

    def test_json_loader_rejects_invalid_or_non_object_content(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "value.json"
            for contents, message in (("{", "invalid JSON"), ("[]", "JSON object")):
                with self.subTest(message=message):
                    path.write_text(contents, encoding="utf-8")
                    with self.assertRaisesRegex(ValueError, message):
                        native_marketplace.load_json(path)

    def test_discovery_rejects_invalid_skill_entries(self) -> None:
        cases = (
            ("file", "", "must be a plugin directory"),
            ("directory", "", "must be a skills directory"),
            ("missing", "", "must contain SKILL.md"),
            ("skill", "name: 7\ndescription: valid description used for testing this skill entry", "name must be a string"),
            ("skill", "name: sample\ndescription: 7", "description must be a string"),
            ("skill", "name: other\ndescription: valid description used for testing this skill entry", "name must match"),
            ("upper", "name: Invalid\ndescription: valid description used for testing this skill entry", "lowercase kebab-case"),
        )
        for kind, metadata, message in cases:
            with self.subTest(message=message), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                plugins = root / "plugins"
                plugins.mkdir()
                name = "Invalid" if kind == "upper" else "sample"
                plugin = plugins / name
                if kind == "file":
                    plugin.write_text("not a directory", encoding="utf-8")
                else:
                    plugin.mkdir()
                path = plugin / "skills" / name
                if kind not in {"file", "directory"}:
                    path.mkdir(parents=True)
                if kind in {"skill", "upper"}:
                    (path / "SKILL.md").write_text(
                        f"---\n{metadata}\n---\n\n# Skill\n\nInstructions long enough to pass the normal quality requirements for this test case.\n",
                        encoding="utf-8",
                    )
                with (
                    mock.patch.object(native_marketplace, "ROOT", root),
                    mock.patch.object(native_marketplace, "PLUGINS_ROOT", plugins),
                ):
                    with self.assertRaisesRegex(ValueError, message):
                        native_marketplace.discover_skills()

    def test_plugin_version_uses_compatibility_manifest_or_none(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            plugins = Path(directory)
            compatibility = plugins / "weather/.codex-plugin/plugin.json"
            compatibility.parent.mkdir(parents=True)
            compatibility.write_text('{"version": "1.2.3"}', encoding="utf-8")
            with mock.patch.object(native_marketplace, "PLUGINS_ROOT", plugins):
                self.assertEqual(native_marketplace.plugin_version("weather"), "1.2.3")
                self.assertIsNone(native_marketplace.plugin_version("missing"))

    def test_generation_rejects_version_mismatch_and_symlink_root(self) -> None:
        with mock.patch.object(native_marketplace, "discover_skills", return_value={}):
            with self.assertRaisesRegex(ValueError, "exactly one generated version"):
                native_marketplace.generate_plugins({"unexpected": "1.0.0"})

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            target = root / "target"
            target.mkdir()
            link = root / "plugins"
            link.symlink_to(target, target_is_directory=True)
            with mock.patch.object(native_marketplace, "PLUGINS_ROOT", link):
                with self.assertRaisesRegex(ValueError, "must be a real directory"):
                    native_marketplace.discover_skills()

    def test_presentation_metadata_contract_is_enforced(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            skill = Path(directory) / "weather"
            agents = skill / "agents"
            agents.mkdir(parents=True)
            publisher = skill / "publisher.yaml"

            cases = (
                (
                    "Weather",
                    "Use $weather for current conditions.",
                    ["Current conditions", "Current conditions"],
                    "short_description must be 25 to 64",
                ),
                (
                    "Current weather for your location",
                    "Use this skill for current conditions.",
                    ["Current conditions", "Short forecast"],
                    r"default_prompt must contain \$weather",
                ),
                (
                    "Current weather for your location",
                    "Use $weather-summary for current conditions.",
                    ["Current conditions", "Short forecast"],
                    r"default_prompt must contain \$weather",
                ),
                (
                    "Current weather for your location",
                    "Use $weather for current conditions.",
                    ["Current conditions"],
                    "capabilities must contain 2 to 5",
                ),
                (
                    "Current weather for your location",
                    "Use $weather for current conditions.",
                    ["Current conditions", "Current conditions"],
                    "capabilities must be unique",
                ),
                (
                    "Current weather for your location",
                    "Use $weather for current conditions.",
                    ["Current conditions", "Replace with another distinct user outcome"],
                    "capabilities contain scaffold text",
                ),
            )
            for short_description, prompt, capabilities, message in cases:
                with self.subTest(message=message):
                    (agents / "openai.yaml").write_text(
                        "interface:\n"
                        "  display_name: Weather\n"
                        f"  short_description: {short_description}\n"
                        f"  default_prompt: {prompt}\n",
                        encoding="utf-8",
                    )
                    publisher.write_text(
                        "category: Weather\ncapabilities:\n"
                        + "".join(f"  - {value}\n" for value in capabilities),
                        encoding="utf-8",
                    )
                    with self.assertRaisesRegex(ValueError, message):
                        native_marketplace.load_skill_presentation(skill)


class RepositoryValidationTests(unittest.TestCase):
    def run_validation(
        self,
        marketplace: dict[str, object],
        plugin_entries: dict[str, str],
        allow_pending: bool = False,
        deprecations: dict[str, object] | None = None,
    ) -> int:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            marketplace_path = root / "marketplace.json"
            marketplace_path.write_text(json.dumps(marketplace), encoding="utf-8")
            deprecations_path = root / "deprecations.json"
            deprecations_path.write_text(
                json.dumps(
                    deprecations
                    or {"marketplace": "codex-marketplace", "plugins": []}
                ),
                encoding="utf-8",
            )
            plugins = root / "plugins"
            plugins.mkdir()
            for name, kind in plugin_entries.items():
                path = plugins / name
                if kind == "directory":
                    path.mkdir()
                else:
                    path.write_text("invalid", encoding="utf-8")
            arguments = ["validate.py"]
            if allow_pending:
                arguments.append("--allow-pending-publish")
            with (
                mock.patch.object(sys, "argv", arguments),
                mock.patch.object(marketplace_validate, "MARKETPLACE_PATH", marketplace_path),
                mock.patch.object(
                    marketplace_validate,
                    "DEPRECATIONS_PATH",
                    deprecations_path,
                ),
                mock.patch.object(marketplace_validate, "PLUGINS_ROOT", plugins),
                mock.patch.object(marketplace_validate, "discover_skills", return_value={}),
            ):
                return marketplace_validate.main()

    def test_marketplace_rejects_duplicate_entries(self) -> None:
        entry = {"name": "weather"}
        self.assertEqual(
            self.run_validation({"plugins": [entry, entry]}, {}),
            1,
        )

    def test_unknown_marketplace_entry_is_pending_or_rejected(self) -> None:
        marketplace = {"plugins": [{"name": "weather"}]}
        self.assertEqual(self.run_validation(marketplace, {}), 1)
        self.assertEqual(self.run_validation(marketplace, {}, allow_pending=True), 0)

    def test_invalid_retirement_records_are_rejected(self) -> None:
        records = (
            {"marketplace": "other", "plugins": []},
            {"marketplace": "codex-marketplace", "plugins": {}},
            {"marketplace": "codex-marketplace", "plugins": ["bad"]},
            {
                "marketplace": "codex-marketplace",
                "plugins": [
                    {
                        "name": "weather",
                        "lastVersion": "bad",
                        "lastTag": "skill/weather/vbad",
                    }
                ],
            },
            {
                "marketplace": "codex-marketplace",
                "plugins": [
                    {
                        "name": "retired",
                        "lastVersion": "1.0.0",
                        "lastTag": "skill/retired/v1.0.0",
                    },
                    {
                        "name": "retired",
                        "lastVersion": "1.0.0",
                        "lastTag": "skill/retired/v1.0.0",
                    },
                ],
            },
        )
        for record in records:
            with self.subTest(record=record):
                self.assertEqual(self.run_validation({"plugins": []}, {}, deprecations=record), 1)

class PluginContractTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary_directory.cleanup)
        self.plugins = Path(self.temporary_directory.name)
        self.identifier = "weather"
        root = self.plugins / self.identifier
        (root / ".codex-plugin").mkdir(parents=True)
        (root / "skills" / self.identifier).mkdir(parents=True)
        for path in (
            root / "plugin.json",
            root / ".codex-plugin/plugin.json",
            root / "skills" / self.identifier / "SKILL.md",
        ):
            path.write_text("placeholder", encoding="utf-8")
        agents = root / "skills" / self.identifier / "agents"
        agents.mkdir()
        (agents / "openai.yaml").write_text(
            "interface:\n"
            "  display_name: Weather\n"
            "  short_description: Get current weather information\n"
            "  default_prompt: Use $weather for this request.\n",
            encoding="utf-8",
        )
        (root / "skills" / self.identifier / "publisher.yaml").write_text(
            "category: Productivity\n"
            "capabilities:\n"
            "  - Current weather\n"
            "  - Short local forecast\n",
            encoding="utf-8",
        )
        self.portable = {
            "$schema": native_marketplace.PORTABLE_PLUGIN_SCHEMA,
            "name": self.identifier,
            "version": "1.0.0",
            "description": "Weather description",
            "author": {"name": "Stephen Clarke"},
        }
        self.compatibility = {
            "name": self.identifier,
            "version": "1.0.0",
            "description": "Weather description",
            "author": {"name": "Stephen Clarke"},
            "skills": "./skills/",
            "interface": {
                "displayName": "Weather",
                "shortDescription": "Get current weather information",
                "longDescription": "Weather",
                "developerName": "Stephen Clarke",
                "category": "Productivity",
                "capabilities": ["Current weather", "Short local forecast"],
                "defaultPrompt": ["Use $weather for this request."],
            },
        }
        self.portable["extensions"] = {
            "com.openai": {"interface": copy.deepcopy(self.compatibility["interface"])}
        }

    def validate(
        self,
        portable: dict[str, object],
        compatibility: dict[str, object],
        metadata: dict[str, object] | None = None,
    ) -> bool:
        with (
            mock.patch.object(validate_plugin_contract, "PLUGINS_ROOT", self.plugins),
            mock.patch.object(
                validate_plugin_contract,
                "load_json",
                side_effect=[portable, compatibility],
            ),
            mock.patch.object(
                validate_plugin_contract,
                "parse_frontmatter",
                return_value=metadata
                or {"name": self.identifier, "description": "Weather description"},
            ),
        ):
            return validate_plugin_contract.validate_plugin(self.identifier, False)

    def test_contract_rejects_invalid_portable_fields(self) -> None:
        scenarios: list[tuple[dict[str, object], str]] = []
        missing = copy.deepcopy(self.portable)
        del missing["description"]
        scenarios.append((missing, "missing description"))
        wrong_name = copy.deepcopy(self.portable)
        wrong_name["name"] = "other"
        scenarios.append((wrong_name, "invalid name or version"))
        empty_description = copy.deepcopy(self.portable)
        empty_description["description"] = ""
        scenarios.append((empty_description, "requires a description"))
        no_extension = copy.deepcopy(self.portable)
        del no_extension["extensions"]
        scenarios.append((no_extension, "missing extensions"))
        bad_extension = copy.deepcopy(self.portable)
        bad_extension["extensions"] = {}
        scenarios.append((bad_extension, "requires extensions.com.openai"))
        for portable, message in scenarios:
            with self.subTest(message=message):
                with self.assertRaisesRegex(ValueError, message):
                    self.validate(portable, copy.deepcopy(self.compatibility))

    def test_contract_rejects_invalid_compatibility_fields(self) -> None:
        scenarios: list[tuple[dict[str, object], str]] = []
        missing = copy.deepcopy(self.compatibility)
        del missing["author"]
        scenarios.append((missing, "missing author"))
        wrong_version = copy.deepcopy(self.compatibility)
        wrong_version["version"] = "invalid"
        scenarios.append((wrong_version, "invalid name or version"))
        disagreement = copy.deepcopy(self.compatibility)
        disagreement["description"] = "Different"
        scenarios.append((disagreement, "manifests disagree"))
        bad_author = copy.deepcopy(self.compatibility)
        bad_author["author"] = {}
        scenarios.append((bad_author, "requires author.name"))
        bad_skills = copy.deepcopy(self.compatibility)
        bad_skills["skills"] = "./skill/"
        scenarios.append((bad_skills, "invalid skills path"))
        bad_interface = copy.deepcopy(self.compatibility)
        bad_interface["interface"] = []
        scenarios.append((bad_interface, "interface must be an object"))
        bad_label = copy.deepcopy(self.compatibility)
        bad_label["interface"]["displayName"] = ""
        scenarios.append((bad_label, "requires displayName"))
        bad_capabilities = copy.deepcopy(self.compatibility)
        bad_capabilities["interface"]["capabilities"] = [""]
        scenarios.append((bad_capabilities, "capabilities must be an array"))
        bad_prompts = copy.deepcopy(self.compatibility)
        bad_prompts["interface"]["defaultPrompt"] = []
        scenarios.append((bad_prompts, "defaultPrompt must contain"))
        for compatibility, message in scenarios:
            with self.subTest(message=message):
                with self.assertRaisesRegex(ValueError, message):
                    self.validate(copy.deepcopy(self.portable), compatibility)

    def test_contract_rejects_invalid_skill_metadata(self) -> None:
        with self.assertRaisesRegex(ValueError, "frontmatter is invalid"):
            self.validate(
                copy.deepcopy(self.portable),
                copy.deepcopy(self.compatibility),
                {"name": "other", "description": "Weather description"},
            )

    def test_pending_contract_accepts_stale_generated_presentation(self) -> None:
        stale = copy.deepcopy(self.compatibility)
        stale["interface"]["shortDescription"] = "Old description"
        with (
            mock.patch.object(validate_plugin_contract, "PLUGINS_ROOT", self.plugins),
            mock.patch.object(
                validate_plugin_contract,
                "load_json",
                side_effect=[copy.deepcopy(self.portable), stale],
            ),
            mock.patch.object(
                validate_plugin_contract,
                "parse_frontmatter",
                return_value={"name": self.identifier, "description": "Weather description"},
            ),
        ):
            self.assertFalse(validate_plugin_contract.validate_plugin(self.identifier, True))


class PolicyAndCommitTests(unittest.TestCase):
    def test_policy_rejects_short_description_and_unsafe_tree(self) -> None:
        with self.assertRaisesRegex(ValueError, "at least"):
            skill_policy.validate_description("short", "description")

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            target = root / "target"
            target.mkdir()
            link = root / "skill"
            link.symlink_to(target, target_is_directory=True)
            with self.assertRaisesRegex(ValueError, "must not be a symbolic link"):
                skill_policy.validate_skill_tree(link, root)

            file_root = root / "files"
            file_root.mkdir()
            (file_root / "large").write_bytes(b"xx")
            with mock.patch.object(skill_policy, "MAXIMUM_SKILL_BYTES", 1):
                with self.assertRaisesRegex(ValueError, "total limit"):
                    skill_policy.validate_skill_tree(file_root, root)

    def test_release_tag_reader_rejects_failures_and_invalid_tags(self) -> None:
        with mock.patch.object(
            skill_versions.subprocess,
            "run",
            return_value=completed(1, stderr="cannot list"),
        ):
            with self.assertRaisesRegex(ValueError, "cannot read release tags"):
                skill_versions.latest_tagged_version("weather")

    def test_tagged_skill_versions_returns_each_highest_release(self) -> None:
        with mock.patch.object(
            skill_versions.subprocess,
            "run",
            return_value=completed(
                stdout=(
                    "skill/retired/v2.0.0\n"
                    "skill/weather/v1.0.0\n"
                    "skill/weather/v1.2.0\n"
                )
            ),
        ):
            self.assertEqual(
                skill_versions.tagged_skill_versions(),
                {"retired": "2.0.0", "weather": "1.2.0"},
            )

        for result, message in (
            (completed(1, stderr="cannot list"), "cannot read skill release tags"),
            (completed(stdout="skill/weather/vbad\n"), "invalid skill release tag"),
        ):
            with (
                self.subTest(message=message),
                mock.patch.object(skill_versions.subprocess, "run", return_value=result),
                self.assertRaisesRegex(ValueError, message),
            ):
                skill_versions.tagged_skill_versions()

        with mock.patch.object(
            skill_versions.subprocess,
            "run",
            return_value=completed(stdout="skill/weather/vbad\n"),
        ):
            with self.assertRaisesRegex(ValueError, "invalid release tag"):
                skill_versions.latest_tagged_version("weather")

    def test_commit_parser_and_new_skill_input_errors(self) -> None:
        self.assertIsNone(conventional_commits.parse(""))
        commit = conventional_commits.parse("docs: update guide")
        self.assertIsNotNone(commit)
        self.assertIsNone(conventional_commits.version_bump(commit))

        with self.assertRaisesRegex(ValueError, "lowercase kebab-case"):
            new_skill.create_skill("Invalid", "A valid description that is long enough for testing.")
        with self.assertRaisesRegex(ValueError, "must not be empty"):
            new_skill.create_skill("valid", "")
        with self.assertRaisesRegex(ValueError, "CATEGORY must not be empty"):
            new_skill.create_skill(
                "valid",
                "A valid description that is long enough for testing.",
            )
        derived = new_skill.default_short_description("Use " + "x" * 80)
        self.assertEqual(len(derived), 64)
        self.assertTrue(derived.startswith("Use "))

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            plugins = root / "plugins"
            with (
                mock.patch.object(new_skill, "ROOT", root),
                mock.patch.object(new_skill, "PLUGINS_ROOT", plugins),
                self.assertRaisesRegex(ValueError, "1 to 128 characters"),
            ):
                new_skill.create_skill(
                    "valid",
                    "A valid description that is long enough for testing.",
                    category="Utilities",
                    default_prompt="x" * 129,
                )
            self.assertFalse((plugins / "valid").exists())

    def test_new_skill_validates_all_metadata_before_creating_files(self) -> None:
        cases = (
            ({"display_name": "x" * 81}, "DISPLAY_NAME must be 1 to 80"),
            ({"short_description": "too short"}, "SHORT_DESCRIPTION must be 25 to 64"),
            ({"category": "Operations\nSupport"}, "CATEGORY must be one line"),
            ({"capability": "x" * 121}, "CAPABILITY must be 1 to 120"),
            (
                {"default_prompt": "Use $valid-summary for relevant requests."},
                r"DEFAULT_PROMPT must contain \$valid",
            ),
        )
        for values, message in cases:
            with self.subTest(message=message), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                plugins = root / "plugins"
                arguments = {
                    "category": "Utilities",
                    **values,
                }
                with (
                    mock.patch.object(new_skill, "ROOT", root),
                    mock.patch.object(new_skill, "PLUGINS_ROOT", plugins),
                    self.assertRaisesRegex(ValueError, message),
                ):
                    new_skill.create_skill(
                        "valid",
                        "A valid description that is long enough for testing.",
                        **arguments,
                    )
                self.assertFalse((plugins / "valid").exists())

    def test_pull_request_validation_covers_non_release_changes(self) -> None:
        with mock.patch.object(
            check_conventional_commits,
            "parse",
            return_value=None,
        ):
            errors = check_conventional_commits.validate_pull_request(
                "base", "head", "invalid", False
            )
            self.assertIn("not a Conventional Commit", errors[0])

        with (
            mock.patch.object(
                check_conventional_commits,
                "parse",
                return_value=conventional_commits.parse("docs: update guide"),
            ),
            mock.patch.object(
                check_conventional_commits,
                "changes_generated_output_between",
                return_value=False,
            ),
            mock.patch.object(
                check_conventional_commits,
                "changed_skill_ids_between",
                return_value=set(),
            ),
        ):
            self.assertEqual(
                check_conventional_commits.validate_pull_request(
                    "base", "head", "docs: update guide", False
                ),
                [],
            )


if __name__ == "__main__":
    unittest.main()
