import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock


ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

import install_smoke_test  # noqa: E402


class NativeMarketplaceTests(unittest.TestCase):
    BASE_SKILL = (
        "---\n"
        "name: example-review-skill\n"
        "description: Review a supplied project artefact and report verified findings, uncertainty, and the next action.\n"
        "---\n\n"
        "# Example Review Skill\n\n"
        "## Instructions\n\n"
        "1. Inspect the supplied artefact.\n"
        "2. Separate confirmed findings from uncertainty.\n"
        "3. State the next action.\n"
    )

    def write_presentation_metadata(
        self,
        source: Path,
        display_name: str,
        short_description: str,
    ) -> None:
        agents = source / "agents"
        agents.mkdir()
        (agents / "openai.yaml").write_text(
            "interface:\n"
            f"  display_name: {display_name}\n"
            f"  short_description: {short_description}\n"
            f"  default_prompt: Use ${source.name} for this request.\n",
            encoding="utf-8",
        )
        (source / "publisher.yaml").write_text(
            "category: Productivity\n"
            "capabilities:\n"
            "  - Evidence-led review\n"
            "  - Clear next-action guidance\n",
            encoding="utf-8",
        )

    def run_command(self, directory: Path, *arguments: str) -> subprocess.CompletedProcess[str]:
        command = arguments
        if os.environ.get("COVERAGE_ACTIVE") == "1" and arguments[0] == sys.executable:
            command = (
                sys.executable,
                "-m",
                "coverage",
                "run",
                "--parallel-mode",
                "--branch",
                "--source=scripts",
                *arguments[1:],
            )
        return subprocess.run(command, cwd=directory, capture_output=True, text=True, check=False)

    def copy_repository(self, repository: Path) -> None:
        shutil.copytree(
            ROOT,
            repository,
            symlinks=True,
            ignore=shutil.ignore_patterns(
                ".coverage*",
                ".git",
                ".venv",
                "__pycache__",
                "node_modules",
                ".terraform",
                "build",
                "target",
                "release-plan.json",
            ),
        )
        shutil.rmtree(repository / "plugins")
        (repository / ".agents/plugins/marketplace.json").unlink(missing_ok=True)
        source = (
            repository
            / "plugins/example-review-skill/skills/example-review-skill"
        )
        source.mkdir(parents=True)
        (source / "SKILL.md").write_text(self.BASE_SKILL, encoding="utf-8")
        self.write_presentation_metadata(
            source,
            "Example Review Skill",
            "Review supplied project artefacts",
        )
        result = self.run_command(
            repository,
            sys.executable,
            "scripts/prepare_release.py",
            "--bootstrap",
            "--apply",
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def write_skill(
        self,
        repository: Path,
        identifier: str,
        description: str = "Produce a concise incident summary when incident evidence is supplied.",
    ) -> Path:
        source = repository / "plugins" / identifier / "skills" / identifier
        source.mkdir(parents=True)
        title = identifier.replace("-", " ").title()
        (source / "SKILL.md").write_text(
            "---\n"
            f"name: {identifier}\n"
            f"description: {description}\n"
            "---\n\n"
            f"# {title}\n\n"
            "## Instructions\n\n"
            "1. Inspect the supplied information and identify the requested outcome.\n"
            "2. Separate confirmed evidence from uncertainty and unsupported assumptions.\n"
            "3. Produce the requested result with a clear next action.\n",
            encoding="utf-8",
        )
        self.write_presentation_metadata(
            source,
            title,
            f"Use {title} to produce a clear result",
        )
        return source

    def fixture_repository(self) -> tuple[tempfile.TemporaryDirectory[str], Path, str]:
        temporary_directory = tempfile.TemporaryDirectory()
        repository = Path(temporary_directory.name) / "marketplace"
        self.copy_repository(repository)
        for arguments in (
            ("git", "init", "-b", "main"),
            ("git", "config", "user.email", "tests@example.test"),
            ("git", "config", "user.name", "Marketplace Tests"),
            ("git", "config", "gc.auto", "0"),
            ("git", "config", "maintenance.auto", "false"),
            ("git", "add", "."),
            ("git", "commit", "-m", "chore: seed marketplace"),
        ):
            result = self.run_command(repository, *arguments)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        base = self.run_command(repository, "git", "rev-parse", "HEAD")
        self.assertEqual(base.returncode, 0, base.stderr)
        return temporary_directory, repository, base.stdout.strip()

    def commit(self, repository: Path, message: str) -> None:
        self.assertEqual(self.run_command(repository, "git", "add", ".").returncode, 0)
        result = self.run_command(repository, "git", "commit", "-m", message)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def tag_release(self, repository: Path, identifier: str, version: str) -> None:
        result = self.run_command(
            repository,
            "git",
            "tag",
            "-a",
            f"skill/{identifier}/v{version}",
            "-m",
            f"Skill release {identifier} {version}",
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def apply_release(self, repository: Path, base: str, *options: str) -> dict:
        result = self.run_command(
            repository,
            sys.executable,
            "scripts/prepare_release.py",
            base,
            "HEAD",
            "--apply",
            "--output",
            "release-plan.json",
            *options,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        return json.loads((repository / "release-plan.json").read_text())

    def check_commits(
        self,
        repository: Path,
        base: str,
        title: str | None = None,
    ) -> subprocess.CompletedProcess[str]:
        command = [
            sys.executable,
            "scripts/check_conventional_commits.py",
            base,
            "HEAD",
        ]
        if title is not None:
            command.extend(("--pull-request-title", title))
        return self.run_command(repository, *command)

    def bootstrap(self, repository: Path) -> dict:
        result = self.run_command(
            repository,
            sys.executable,
            "scripts/prepare_release.py",
            "--bootstrap",
            "--apply",
            "--output",
            "release-plan.json",
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        return json.loads((repository / "release-plan.json").read_text())

    def test_generator_changes_bump_the_published_package_without_skill_edits(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            self.tag_release(repository, "example-review-skill", "1.0.0")
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            original_source = source.read_bytes()
            generator = repository / "scripts/native_marketplace.py"
            generator.write_text(generator.read_text().replace(
                '"author": {"name": DEVELOPER_NAME}',
                '"author": {"name": "Example Author"}',
            ))
            self.commit(repository, "fix: correct generated publisher identity")
            plugin = repository / "plugins/example-review-skill"
            (plugin / "plugin.json").unlink()
            (plugin / ".codex-plugin/plugin.json").unlink()
            (plugin / ".codex-plugin").rmdir()

            plan = self.apply_release(repository, base, "--tag-versions-only")

            self.assertEqual(plan["planned"], {})
            self.assertEqual(plan["updated"], {"example-review-skill": "1.0.1"})
            manifest = json.loads((plugin / "plugin.json").read_text())
            self.assertEqual(manifest["version"], "1.0.1")
            self.assertEqual(manifest["author"], {"name": "Example Author"})
            self.assertEqual(source.read_bytes(), original_source)
            self.assertEqual(
                self.run_command(repository, sys.executable, "scripts/validate.py").returncode, 0,
            )

    def test_repository_documentation_changes_preserve_package_versions(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            self.tag_release(repository, "example-review-skill", "1.0.0")
            guide = repository / "README.md"
            guide.write_text(guide.read_text() + "\nAdditional operator guidance.\n")
            self.commit(repository, "docs: clarify repository setup")

            plan = self.apply_release(repository, base)

            self.assertEqual(plan["updated"], {})
            manifest = repository / "plugins/example-review-skill/plugin.json"
            self.assertEqual(json.loads(manifest.read_text())["version"], "1.0.0")

    def test_generator_and_skill_changes_do_not_double_bump_a_package(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            self.tag_release(repository, "example-review-skill", "1.0.0")
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            source.write_text(source.read_text() + "\nAdditional review guidance.\n")
            generator = repository / "scripts/native_marketplace.py"
            generator.write_text(generator.read_text().replace(
                '"author": {"name": DEVELOPER_NAME}',
                '"author": {"name": "Example Author"}',
            ))
            self.commit(repository, "fix(example-review-skill): clarify review and publisher")

            plan = self.apply_release(repository, base)

            self.assertEqual(plan["updated"], {"example-review-skill": "1.0.1"})

    def test_generation_bumps_only_packages_whose_output_changes(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            self.tag_release(repository, "example-review-skill", "1.0.0")
            self.write_skill(repository, "another-skill")
            self.commit(repository, "feat(another-skill): add another skill")
            self.apply_release(repository, base)
            self.commit(repository, "chore(release): publish another skill")
            self.tag_release(repository, "another-skill", "1.0.0")
            base = self.run_command(repository, "git", "rev-parse", "HEAD").stdout.strip()
            generator = repository / "scripts/native_marketplace.py"
            generator.write_text(generator.read_text().replace(
                '"author": {"name": DEVELOPER_NAME}',
                '"author": {"name": "Example Author" if identifier == "another-skill" else DEVELOPER_NAME}',
            ))
            self.commit(repository, "fix: correct one generated publisher")

            plan = self.apply_release(repository, base)

            self.assertEqual(plan["updated"], {"another-skill": "1.0.1"})
            manifest = repository / "plugins/example-review-skill/plugin.json"
            self.assertEqual(json.loads(manifest.read_text())["version"], "1.0.0")

    def test_existing_skill_is_versioned_without_copying_source(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            original_source = source.read_bytes()
            source.write_text(source.read_text() + "\nAdditional review guidance.\n")
            self.commit(repository, "feat(example-review-skill): add review guidance")
            plan = self.apply_release(repository, base)
            self.assertEqual(plan["updated"], {"example-review-skill": "1.1.0"})
            manifest = json.loads(
                (repository / "plugins/example-review-skill/.codex-plugin/plugin.json").read_text()
            )
            self.assertEqual(manifest["version"], "1.1.0")
            portable_manifest = json.loads(
                (repository / "plugins/example-review-skill/plugin.json").read_text()
            )
            self.assertEqual(
                portable_manifest["$schema"],
                "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
            )
            self.assertEqual(portable_manifest["version"], "1.1.0")
            self.assertNotEqual(source.read_bytes(), original_source)
            self.assertEqual(
                list(repository.glob("plugins/*/skills/*/SKILL.md")),
                [source],
            )
            self.assertFalse((repository / "skills").exists())
            validation = self.run_command(repository, sys.executable, "scripts/validate.py")
            self.assertEqual(validation.returncode, 0, validation.stdout + validation.stderr)
            self.assertEqual(
                self.run_command(repository, "git", "add", ".agents/plugins", "plugins").returncode,
                0,
            )
            release_commit = self.run_command(
                repository,
                "git",
                "commit",
                "-m",
                "chore(release): publish generated plugins",
            )
            self.assertEqual(release_commit.returncode, 0, release_commit.stdout + release_commit.stderr)
            tags = repository / "skill-tags.txt"
            tag_result = self.run_command(
                repository,
                sys.executable,
                "scripts/create_skill_tags.py",
                "release-plan.json",
                "--output",
                str(tags),
            )
            self.assertEqual(tag_result.returncode, 0, tag_result.stdout + tag_result.stderr)
            tag = "skill/example-review-skill/v1.1.0"
            self.assertEqual(tags.read_text().strip(), tag)
            tagged_commit = self.run_command(repository, "git", "rev-list", "-n", "1", tag)
            head_commit = self.run_command(repository, "git", "rev-parse", "HEAD")
            self.assertEqual(tagged_commit.stdout.strip(), head_commit.stdout.strip())

    def test_second_release_accepts_the_previous_generated_metadata_commit(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            source.write_text(source.read_text() + "\nFirst published correction.\n")
            self.commit(repository, "fix(example-review-skill): correct review guidance")
            first_source_head = self.run_command(
                repository, "git", "rev-parse", "HEAD"
            ).stdout.strip()
            self.apply_release(repository, base)
            self.commit(repository, "chore(release): publish generated plugins")

            source.write_text(source.read_text() + "\nSecond published correction.\n")
            self.commit(repository, "fix(example-review-skill): clarify review guidance")
            result = self.run_command(
                repository,
                sys.executable,
                "scripts/check_conventional_commits.py",
                first_source_head,
                "HEAD",
                "--allow-generated-release-commits",
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

            plan = self.apply_release(repository, first_source_head)
            self.assertEqual(plan["updated"], {"example-review-skill": "1.0.2"})

    def test_new_skill_is_generated_at_one_zero_zero(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            source = self.write_skill(repository, "incident-summary")
            reference = source / "references/output-format.md"
            reference.parent.mkdir()
            reference.write_text("# Output format\n", encoding="utf-8")
            self.commit(repository, "feat(incident-summary): add incident summary skill")
            plan = self.apply_release(repository, base)
            self.assertEqual(plan["updated"], {"incident-summary": "1.0.0"})
            manifest = json.loads(
                (repository / "plugins/incident-summary/plugin.json").read_text()
            )
            self.assertEqual(manifest["version"], "1.0.0")
            compatibility = json.loads(
                (repository / "plugins/incident-summary/.codex-plugin/plugin.json").read_text()
            )
            self.assertEqual(
                compatibility["interface"]["capabilities"],
                ["Evidence-led review", "Clear next-action guidance"],
            )
            self.assertEqual(
                compatibility["interface"]["defaultPrompt"],
                ["Use $incident-summary for this request."],
            )
            marketplace = json.loads((repository / ".agents/plugins/marketplace.json").read_text())
            self.assertIn("incident-summary", {entry["name"] for entry in marketplace["plugins"]})
            self.assertTrue(reference.is_file())
            self.assertEqual(
                list(repository.glob("plugins/incident-summary/**/output-format.md")),
                [reference],
            )

    def test_plugin_root_rejects_unversioned_contributor_content(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            unsupported = repository / "plugins/example-review-skill/assets/example.txt"
            unsupported.parent.mkdir()
            unsupported.write_text("unversioned content", encoding="utf-8")
            result = self.run_command(repository, sys.executable, "scripts/validate.py")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("unsupported plugin-root entries: assets", result.stderr)

    def test_bootstrap_tags_the_initial_generated_skill(self):
        temporary_directory, repository, _ = self.fixture_repository()
        with temporary_directory:
            plan = self.bootstrap(repository)
            self.assertTrue(plan["bootstrap"])
            self.assertEqual(plan["updated"], {"example-review-skill": "1.0.0"})
            initial_release = self.run_command(
                repository,
                "git",
                "commit",
                "--allow-empty",
                "-m",
                "chore(release): publish generated plugins",
            )
            self.assertEqual(initial_release.returncode, 0, initial_release.stdout + initial_release.stderr)
            tags = repository / "skill-tags.txt"
            tag_result = self.run_command(
                repository,
                sys.executable,
                "scripts/create_skill_tags.py",
                "release-plan.json",
                "--output",
                str(tags),
            )
            self.assertEqual(tag_result.returncode, 0, tag_result.stdout + tag_result.stderr)
            self.assertEqual(tags.read_text().strip(), "skill/example-review-skill/v1.0.0")

    def test_multiple_unpublished_skill_commits_are_released_together(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            existing = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            existing.write_text(existing.read_text() + "\nQueued change.\n")
            self.commit(repository, "feat(example-review-skill): add queued guidance")
            self.write_skill(repository, "incident-summary")
            self.commit(repository, "feat(incident-summary): add incident summary skill")
            plan = self.apply_release(repository, base)
            self.assertEqual(
                plan["updated"],
                {"example-review-skill": "1.1.0", "incident-summary": "1.0.0"},
            )

    def test_breaking_skill_removal_cleans_generated_output(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            self.tag_release(repository, "example-review-skill", "1.0.0")
            shutil.rmtree(repository / "plugins/example-review-skill")
            self.commit(repository, "feat(example-review-skill)!: remove retired review skill")
            check = self.run_command(
                repository,
                sys.executable,
                "scripts/check_conventional_commits.py",
                base,
                "HEAD",
            )
            self.assertEqual(check.returncode, 0, check.stdout + check.stderr)
            plan = self.apply_release(repository, base)
            self.assertEqual(plan["removed"], ["example-review-skill"])
            self.assertFalse((repository / "plugins/example-review-skill").exists())
            retirements = json.loads(
                (repository / ".agents/plugins/deprecations.json").read_text()
            )
            self.assertEqual(
                retirements["plugins"],
                [
                    {
                        "name": "example-review-skill",
                        "lastVersion": "1.0.0",
                        "lastTag": "skill/example-review-skill/v1.0.0",
                    }
                ],
            )
            validation = self.run_command(repository, sys.executable, "scripts/validate.py")
            self.assertEqual(validation.returncode, 0, validation.stdout + validation.stderr)

    def test_readded_skill_continues_from_last_release_tag(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            self.tag_release(repository, "example-review-skill", "1.0.0")
            shutil.rmtree(repository / "plugins/example-review-skill")
            self.commit(repository, "feat(example-review-skill)!: remove retired review skill")
            self.apply_release(repository, base)
            self.commit(repository, "chore(release): publish generated plugins")
            restored_base = self.run_command(repository, "git", "rev-parse", "HEAD").stdout.strip()
            self.write_skill(repository, "example-review-skill")
            self.commit(repository, "feat(example-review-skill): restore review skill")
            plan = self.apply_release(repository, restored_base)
            self.assertEqual(plan["updated"], {"example-review-skill": "1.1.0"})
            retirements = json.loads(
                (repository / ".agents/plugins/deprecations.json").read_text()
            )
            self.assertEqual(retirements["plugins"], [])

    def test_restored_skill_can_use_patch_after_deletion(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            self.tag_release(repository, "example-review-skill", "1.0.0")
            shutil.rmtree(repository / "plugins/example-review-skill")
            self.commit(repository, "feat(example-review-skill)!: remove retired review skill")
            self.apply_release(repository, base)
            self.commit(repository, "chore(release): publish generated plugins")
            restored_base = self.run_command(repository, "git", "rev-parse", "HEAD").stdout.strip()
            self.write_skill(repository, "example-review-skill")
            self.commit(repository, "fix(example-review-skill): restore review skill")
            check = self.check_commits(
                repository,
                restored_base,
                "fix(example-review-skill): restore review skill",
            )
            self.assertEqual(check.returncode, 0, check.stdout + check.stderr)
            plan = self.apply_release(repository, restored_base)
            self.assertEqual(plan["updated"], {"example-review-skill": "1.0.1"})

    def test_breaking_change_footer_creates_a_major_version(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            source.write_text(source.read_text() + "\nReplacement review contract.\n")
            self.commit(
                repository,
                "feat(example-review-skill): replace the review contract\n\n"
                "BREAKING CHANGE: Review responses now require an evidence section.",
            )
            plan = self.apply_release(repository, base)
            self.assertEqual(plan["updated"], {"example-review-skill": "2.0.0"})

    def test_release_rejects_a_manifest_and_tag_version_mismatch(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            self.tag_release(repository, "example-review-skill", "1.1.0")
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            source.write_text(source.read_text() + "\nCorrected review guidance.\n")
            self.commit(repository, "fix(example-review-skill): correct review guidance")
            result = self.run_command(
                repository,
                sys.executable,
                "scripts/prepare_release.py",
                base,
                "HEAD",
                "--apply",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("plugin is 1.0.0, latest tag is 1.1.0", result.stderr)

    def test_release_marker_requires_a_tag_not_a_commit_message(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            (repository / "docs/release-note.md").write_text(
                "Contributor-authored release note.\n",
                encoding="utf-8",
            )
            self.commit(repository, "chore(release): publish generated plugins")
            unmarked = self.run_command(
                repository,
                sys.executable,
                "scripts/release_marker.py",
                "find",
            )
            self.assertEqual(unmarked.returncode, 0, unmarked.stdout + unmarked.stderr)
            self.assertEqual(unmarked.stdout, "")
            created = self.run_command(
                repository,
                sys.executable,
                "scripts/release_marker.py",
                "create",
                base,
            )
            self.assertEqual(created.returncode, 0, created.stdout + created.stderr)
            marked = self.run_command(
                repository,
                sys.executable,
                "scripts/release_marker.py",
                "find",
            )
            self.assertEqual(marked.returncode, 0, marked.stdout + marked.stderr)
            head = self.run_command(repository, "git", "rev-parse", "HEAD").stdout.strip()
            self.assertEqual(marked.stdout.strip(), head)

    def test_multiline_yaml_description_is_normalised_in_generated_plugin(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            source.write_text(
                "---\n"
                "name: example-review-skill\n"
                "description: >-\n"
                "  Review a supplied project artefact and report verified findings\n"
                "  with a clear next action.\n"
                "---\n\n"
                "# Example Review Skill\n\n"
                "## Instructions\n\n"
                "1. Inspect the supplied project artefact and identify the requested review.\n"
                "2. Report verified findings, uncertainty and a clear next action for the user.\n"
            )
            self.commit(repository, "fix(example-review-skill): support multiline descriptions")
            self.apply_release(repository, base)
            manifest = json.loads(
                (repository / "plugins/example-review-skill/.codex-plugin/plugin.json").read_text()
            )
            self.assertEqual(
                manifest["description"],
                "Review a supplied project artefact and report verified findings with a clear next action.",
            )

    def test_pull_request_uses_canonical_skill_content_without_pending_copy(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            source.write_text(source.read_text() + "\nPending publication change.\n")
            result = self.run_command(repository, sys.executable, "scripts/validate.py", "--allow-pending-publish")
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertNotIn("pending", result.stdout)

    def test_pending_description_change_is_allowed_in_pull_request_validation(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            source.write_text(
                source.read_text().replace(
                    "report verified findings, uncertainty, and the next action.",
                    "report verified findings, uncertainty, and a clear next action.",
                )
            )
            result = self.run_command(repository, sys.executable, "scripts/validate.py", "--allow-pending-publish")
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("1 pending", result.stdout)

    def test_native_plugin_contract_is_valid(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            result = self.run_command(
                repository,
                sys.executable,
                "scripts/validate_plugin_contract.py",
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_skill_without_substantive_instructions_is_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            skill = repository / "plugins/empty-skill/skills/empty-skill"
            skill.mkdir(parents=True)
            (skill / "SKILL.md").write_text(
                "---\n"
                "name: empty-skill\n"
                "description: Be considered when an empty skill quality test is requested.\n"
                "---\n\n"
                "# Empty Skill\n",
                encoding="utf-8",
            )
            result = self.run_command(
                repository,
                sys.executable,
                "scripts/validate.py",
                "--allow-pending-publish",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("must contain substantive workflow instructions", result.stderr)

    def test_strict_validation_rejects_missing_generated_plugin(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            (repository / "plugins/example-review-skill/plugin.json").unlink()
            (repository / "plugins/example-review-skill/.codex-plugin/plugin.json").unlink()
            (repository / "plugins/example-review-skill/.codex-plugin").rmdir()
            result = self.run_command(repository, sys.executable, "scripts/validate.py")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("missing CI/CD-generated plugin", result.stderr)

    def test_strict_validation_rejects_invalid_generated_manifest(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            manifest_path = repository / "plugins/example-review-skill/plugin.json"
            manifest = json.loads(manifest_path.read_text())
            manifest["version"] = "not-a-version"
            manifest_path.write_text(json.dumps(manifest))
            result = self.run_command(repository, sys.executable, "scripts/validate.py")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("invalid generated plugin manifest", result.stderr)

    def test_strict_validation_rejects_duplicate_json_fields(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            manifest_path = repository / "plugins/example-review-skill/plugin.json"
            manifest_path.write_text(
                manifest_path.read_text(encoding="utf-8").replace(
                    '"name": "example-review-skill",',
                    '"name": "example-review-skill",\n  "name": "duplicate-name",',
                ),
                encoding="utf-8",
            )
            result = self.run_command(repository, sys.executable, "scripts/validate.py")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("duplicate JSON field: name", result.stderr)

    def test_source_validation_rejects_duplicate_yaml_fields(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            skill_path = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            skill_path.write_text(
                skill_path.read_text(encoding="utf-8").replace(
                    "name: example-review-skill\n",
                    "name: example-review-skill\nname: duplicate-name\n",
                ),
                encoding="utf-8",
            )
            result = self.run_command(
                repository,
                sys.executable,
                "scripts/validate.py",
                "--allow-pending-publish",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("duplicate YAML field: name", result.stderr)

    def test_source_validation_rejects_invalid_bundled_script(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            script = (
                repository
                / "plugins/example-review-skill/skills/example-review-skill/scripts/review.py"
            )
            script.parent.mkdir()
            script.write_text("def review(:\n    return 'invalid'\n", encoding="utf-8")

            result = self.run_command(
                repository,
                sys.executable,
                "scripts/validate.py",
                "--allow-pending-publish",
            )

            self.assertNotEqual(result.returncode, 0)
            self.assertIn("failed Python syntax validation line 1", result.stderr)

    def test_strict_validation_rejects_stale_generated_description(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            for relative_path in (
                "plugins/example-review-skill/plugin.json",
                "plugins/example-review-skill/.codex-plugin/plugin.json",
            ):
                manifest_path = repository / relative_path
                manifest = json.loads(manifest_path.read_text())
                manifest["description"] = "Outdated generated description."
                manifest_path.write_text(json.dumps(manifest))
            result = self.run_command(repository, sys.executable, "scripts/validate.py")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("generated plugin description is stale", result.stderr)

    def test_strict_validation_rejects_missing_portable_manifest(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            (repository / "plugins/example-review-skill/plugin.json").unlink()
            result = self.run_command(repository, sys.executable, "scripts/validate.py")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("missing CI/CD-generated plugin", result.stderr)

    def test_strict_validation_rejects_manifest_disagreement(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            manifest_path = repository / "plugins/example-review-skill/.codex-plugin/plugin.json"
            manifest = json.loads(manifest_path.read_text())
            manifest["version"] = "9.9.9"
            manifest_path.write_text(json.dumps(manifest))
            result = self.run_command(repository, sys.executable, "scripts/validate.py")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("generated plugin manifests disagree", result.stderr)

    def test_strict_validation_rejects_invalid_plugin_skills_path(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            manifest_path = repository / "plugins/example-review-skill/.codex-plugin/plugin.json"
            manifest = json.loads(manifest_path.read_text())
            manifest["skills"] = "./skill/"
            manifest_path.write_text(json.dumps(manifest))
            result = self.run_command(repository, sys.executable, "scripts/validate.py")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("generated plugin skills path is invalid", result.stderr)

    def test_strict_validation_uses_the_canonical_skill_content(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            source.write_text(source.read_text() + "\nUpdated source content.\n")
            result = self.run_command(repository, sys.executable, "scripts/validate.py")
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertFalse((repository / "skills").exists())

    def test_strict_validation_accepts_supporting_skill_files_without_a_copy(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            source_reference = (
                repository
                / "plugins/example-review-skill/skills/example-review-skill/references/contract.md"
            )
            source_reference.parent.mkdir()
            source_reference.write_text("current contract", encoding="utf-8")
            result = self.run_command(repository, sys.executable, "scripts/validate.py")
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertEqual(
                list(repository.glob("plugins/*/skills/*/references/contract.md")),
                [source_reference],
            )

    def test_native_contract_rejects_missing_manifest_field(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            manifest_path = repository / "plugins/example-review-skill/.codex-plugin/plugin.json"
            manifest = json.loads(manifest_path.read_text())
            del manifest["author"]
            manifest_path.write_text(json.dumps(manifest))
            result = self.run_command(repository, sys.executable, "scripts/validate_plugin_contract.py")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("compatibility plugin manifest is missing author", result.stderr)

    def test_native_contract_rejects_invalid_portable_schema(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            manifest_path = repository / "plugins/example-review-skill/plugin.json"
            manifest = json.loads(manifest_path.read_text())
            manifest["$schema"] = "https://example.test/plugin.schema.json"
            manifest_path.write_text(json.dumps(manifest))
            result = self.run_command(repository, sys.executable, "scripts/validate_plugin_contract.py")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("portable plugin manifest has an invalid schema", result.stderr)

    def test_native_contract_rejects_malformed_skill_frontmatter(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            skill_path = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            skill_path.write_text("name: example-review-skill\n")
            result = self.run_command(repository, sys.executable, "scripts/validate_plugin_contract.py")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("must begin with YAML frontmatter", result.stderr)

    def test_native_contract_rejects_invalid_default_prompt(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            manifest_path = repository / "plugins/example-review-skill/.codex-plugin/plugin.json"
            manifest = json.loads(manifest_path.read_text())
            manifest["interface"]["defaultPrompt"] = []
            manifest_path.write_text(json.dumps(manifest))
            result = self.run_command(repository, sys.executable, "scripts/validate_plugin_contract.py")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("defaultPrompt must contain", result.stderr)

    def test_catalogue_symlinks_cannot_write_outside_the_checkout(self):
        for relative in (
            ".agents", ".agents/plugins", ".agents/plugins/marketplace.json",
            ".agents/plugins/deprecations.json",
        ):
            with self.subTest(path=relative), tempfile.TemporaryDirectory() as directory:
                repository = Path(directory) / "marketplace"
                self.copy_repository(repository)
                target = repository / relative
                outside = Path(directory) / "outside"
                is_directory = target.is_dir()
                if is_directory:
                    shutil.copytree(target, outside)
                    shutil.rmtree(target)
                    files = list(outside.rglob("*.json"))
                else:
                    shutil.copyfile(target, outside)
                    target.unlink()
                    files = [outside]
                for path in files:
                    path.write_bytes(path.read_bytes() + b"\n")
                original = {path: path.read_bytes() for path in files}
                target.symlink_to(outside, target_is_directory=is_directory)

                validation = self.run_command(
                    repository, sys.executable, "scripts/validate.py", "--allow-pending-publish",
                )
                self.assertNotEqual(validation.returncode, 0)
                self.assertIn("must be a real", validation.stderr)
                result = self.run_command(
                    repository, sys.executable, "scripts/prepare_release.py", "--bootstrap", "--apply",
                )
                self.assertEqual({path: path.read_bytes() for path in files}, original)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("must be a real", result.stderr)

    def test_source_validation_rejects_missing_presentation_metadata(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            metadata_path = (
                repository
                / "plugins/example-review-skill/skills/example-review-skill/agents/openai.yaml"
            )
            metadata_path.unlink()
            result = self.run_command(
                repository,
                sys.executable,
                "scripts/validate.py",
                "--allow-pending-publish",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("agents/openai.yaml must be a real file", result.stderr)

    def test_source_validation_rejects_empty_capabilities(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            metadata_path = (
                repository
                / "plugins/example-review-skill/skills/example-review-skill/publisher.yaml"
            )
            metadata_path.write_text("category: Productivity\ncapabilities: []\n")
            result = self.run_command(
                repository,
                sys.executable,
                "scripts/validate.py",
                "--allow-pending-publish",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("capabilities must contain 2 to 5 entries", result.stderr)

    def test_non_conventional_skill_commit_is_rejected(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            source.write_text(source.read_text() + "\nUnstructured commit message.\n")
            self.commit(repository, "change the skill")
            result = self.run_command(
                repository,
                sys.executable,
                "scripts/check_conventional_commits.py",
                base,
                "HEAD",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("not a Conventional Commit", result.stderr)

    def test_quoted_skill_filenames_keep_breaking_release_intent(self):
        filenames = ("r\u00e9sum\u00e9.md", 'review"guide.md', "review\tguide.md", "review\nguide.md")
        for filename in filenames:
            with self.subTest(filename=filename):
                temporary_directory, repository, base = self.fixture_repository()
                with temporary_directory:
                    self.tag_release(repository, "example-review-skill", "1.0.0")
                    source = repository / "plugins/example-review-skill/skills/example-review-skill"
                    (source / filename).write_text("Updated reusable review guidance.\n")
                    self.commit(repository, "feat(example-review-skill)!: replace reference format")

                    plan = self.apply_release(repository, base)
                    self.assertEqual(plan["planned"], {"example-review-skill": "major"})
                    self.assertEqual(plan["updated"], {"example-review-skill": "2.0.0"})
                    valid = self.check_commits(
                        repository, base, "feat(example-review-skill)!: replace reference format",
                    )
                    self.assertEqual(valid.returncode, 0, valid.stderr)
                    wrong_scope = self.check_commits(
                        repository, base, "feat(other-skill)!: replace reference format",
                    )
                    self.assertNotEqual(wrong_scope.returncode, 0)
                    self.assertIn("must use scope (example-review-skill)", wrong_scope.stderr)

    def test_reference_rename_cannot_hide_a_multi_skill_pull_request(self):
        temporary_directory, repository, _ = self.fixture_repository()
        with temporary_directory:
            destination = self.write_skill(repository, "second-review-skill")
            source = repository / "plugins/example-review-skill/skills/example-review-skill"
            reference = source / "reference.md"
            reference.write_text("A shared reference that Git can detect as a rename.\n")
            self.commit(repository, "chore: seed the second skill and reference")
            base = self.run_command(repository, "git", "rev-parse", "HEAD").stdout.strip()
            self.run_command(repository, "git", "config", "diff.renames", "true")
            reference.rename(destination / reference.name)
            self.commit(repository, "fix(second-review-skill): move reference")

            result = self.check_commits(repository, base, "fix(second-review-skill): move reference")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("pull request changes multiple skills", result.stderr)

    def test_generated_retirement_index_cannot_be_edited_or_deleted(self):
        for delete in (False, True):
            with self.subTest(delete=delete):
                temporary_directory, repository, base = self.fixture_repository()
                with temporary_directory:
                    retirement = repository / ".agents/plugins/deprecations.json"
                    if delete:
                        retirement.unlink()
                    else:
                        retirement.write_text('{"marketplace":"codex-marketplace","plugins":[]}\n')
                    self.commit(repository, "chore: alter retirement index")
                    result = self.check_commits(repository, base, "chore: alter retirement index")
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn("CI/CD-owned", result.stderr)

    def test_generated_output_cannot_be_committed_by_contributor(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            plugin = repository / "plugins/example-review-skill/.codex-plugin/plugin.json"
            plugin.write_text(plugin.read_text().replace("1.0.0", "9.9.9"))
            self.commit(repository, "fix(example-review-skill): alter generated plugin")
            result = self.run_command(
                repository,
                sys.executable,
                "scripts/check_conventional_commits.py",
                base,
                "HEAD",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("CI/CD-owned", result.stderr)

    def test_generated_manifest_cannot_be_deleted_while_skill_remains(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            (repository / "plugins/example-review-skill/plugin.json").unlink()
            self.commit(repository, "fix(example-review-skill): delete generated manifest")
            result = self.run_command(
                repository,
                sys.executable,
                "scripts/check_conventional_commits.py",
                base,
                "HEAD",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("CI/CD-owned", result.stderr)

    def test_mismatched_skill_scope_is_rejected(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            source.write_text(source.read_text() + "\nInvalid scope change.\n")
            self.commit(repository, "fix(other-skill): change review")
            result = self.run_command(
                repository,
                sys.executable,
                "scripts/check_conventional_commits.py",
                base,
                "HEAD",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("must use scope (example-review-skill)", result.stderr)

    def test_pull_request_title_controls_skill_release_intent(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            source.write_text(source.read_text() + "\nTimeline guidance.\n")
            self.commit(repository, "feat(example-review-skill): add timeline guidance")
            result = self.check_commits(
                repository,
                base,
                "feat(example-review-skill): add timeline guidance",
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_pull_request_title_requires_the_skill_scope(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            source.write_text(source.read_text() + "\nTimeline guidance.\n")
            self.commit(repository, "feat(example-review-skill): add timeline guidance")
            result = self.check_commits(repository, base, "feat: add timeline guidance")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("pull request title must use scope (example-review-skill)", result.stderr)

    def test_pull_request_title_matches_highest_commit_release_intent(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            source = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            source.write_text(source.read_text() + "\nTimeline guidance.\n")
            self.commit(repository, "feat(example-review-skill): add timeline guidance")
            result = self.check_commits(
                repository,
                base,
                "fix(example-review-skill): adjust timeline guidance",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("title is patch, commits require minor", result.stderr)

    def test_pull_request_cannot_change_multiple_skills(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            existing = repository / "plugins/example-review-skill/skills/example-review-skill/SKILL.md"
            existing.write_text(existing.read_text() + "\nTimeline guidance.\n")
            self.commit(repository, "feat(example-review-skill): add timeline guidance")
            self.write_skill(repository, "incident-summary")
            self.commit(repository, "feat(incident-summary): add incident summary skill")
            result = self.check_commits(
                repository,
                base,
                "feat(example-review-skill): add timeline guidance",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("use one skill per pull request", result.stderr)

    def test_pull_request_title_for_new_skill_requires_feat(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            self.write_skill(repository, "incident-summary")
            self.commit(repository, "feat(incident-summary): add incident summary skill")
            result = self.check_commits(
                repository,
                base,
                "fix(incident-summary): add incident summary skill",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("new skill must use feat", result.stderr)

    def test_pull_request_title_for_removal_requires_bang(self):
        temporary_directory, repository, base = self.fixture_repository()
        with temporary_directory:
            shutil.rmtree(repository / "plugins/example-review-skill")
            self.commit(repository, "feat(example-review-skill)!: remove review skill")
            result = self.check_commits(
                repository,
                base,
                "feat(example-review-skill): remove review skill",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("requires ! immediately before the colon", result.stderr)

    def test_new_skill_scaffold_creates_valid_source(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            result = self.run_command(
                repository,
                sys.executable,
                "scripts/new_skill.py",
                "--name",
                "incident-summary",
                "--description",
                "Create a concise weather briefing when a location and live conditions are available.",
                "--category",
                "Operations",
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            contents = (
                repository / "plugins/incident-summary/skills/incident-summary/SKILL.md"
            ).read_text()
            self.assertIn("name: incident-summary", contents)
            self.assertIn(
                'description: "Create a concise weather briefing when a location and live conditions are available."',
                contents,
            )
            metadata_root = repository / "plugins/incident-summary/skills/incident-summary"
            self.assertTrue((metadata_root / "agents/openai.yaml").is_file())
            self.assertTrue((metadata_root / "publisher.yaml").is_file())
            interface = (metadata_root / "agents/openai.yaml").read_text()
            self.assertIn(
                'short_description: "Create a concise weather briefing when a location and live"',
                interface,
            )

    def test_make_scaffold_preserves_literal_metadata(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            default_prompt = 'Use $incident-summary for "this user\'s" request.'
            result = self.run_command(
                repository,
                "make",
                "new-skill",
                f"PYTHON={sys.executable}",
                "NAME=incident-summary",
                "DESCRIPTION=Summarise an incident when incident evidence is supplied.",
                "CATEGORY=Operations",
                f"DEFAULT_PROMPT={default_prompt}",
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            metadata = (
                repository
                / "plugins/incident-summary/skills/incident-summary/agents/openai.yaml"
            ).read_text()
            self.assertIn(
                'default_prompt: "Use $incident-summary for \\"this user\'s\\" request."',
                metadata,
            )

    def test_new_skill_scaffold_must_be_completed_before_validation(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            result = self.run_command(
                repository,
                sys.executable,
                "scripts/new_skill.py",
                "--name",
                "incident-summary",
                "--description",
                "Summarise an incident when incident evidence is supplied.",
                "--category",
                "Operations",
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            validation = self.run_command(
                repository,
                sys.executable,
                "scripts/validate.py",
                "--allow-pending-publish",
            )
            self.assertNotEqual(validation.returncode, 0)
            self.assertIn("still contains scaffold text", validation.stderr)

    def test_skill_symbolic_link_is_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            skill_root = repository / "plugins/example-review-skill/skills/example-review-skill"
            (skill_root / "linked.md").symlink_to(repository / "README.md")
            validation = self.run_command(
                repository,
                sys.executable,
                "scripts/validate.py",
                "--allow-pending-publish",
            )
            self.assertNotEqual(validation.returncode, 0)
            self.assertIn("must not be a symbolic link", validation.stderr)

    def test_reserved_skill_directory_is_rejected_before_packaging(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            dependency = (
                repository
                / "plugins/example-review-skill/skills/example-review-skill/node_modules/tool"
            )
            dependency.mkdir(parents=True)
            (dependency / "index.js").write_text("module.exports = {};\n", encoding="utf-8")
            validation = self.run_command(
                repository,
                sys.executable,
                "scripts/validate.py",
                "--allow-pending-publish",
            )
            self.assertNotEqual(validation.returncode, 0)
            self.assertIn("uses reserved path name node_modules", validation.stderr)

    def test_oversized_skill_file_is_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            oversized = (
                repository
                / "plugins/example-review-skill/skills/example-review-skill/oversized.bin"
            )
            oversized.write_bytes(b"x" * (1024 * 1024 + 1))
            validation = self.run_command(
                repository,
                sys.executable,
                "scripts/validate.py",
                "--allow-pending-publish",
            )
            self.assertNotEqual(validation.returncode, 0)
            self.assertIn("exceeds the 1 MiB file limit", validation.stderr)

    def test_skill_file_count_limit_is_enforced(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            skill_root = repository / "plugins/example-review-skill/skills/example-review-skill"
            for index in range(100):
                (skill_root / f"reference-{index}.txt").write_text("reference", encoding="utf-8")
            validation = self.run_command(
                repository,
                sys.executable,
                "scripts/validate.py",
                "--allow-pending-publish",
            )
            self.assertNotEqual(validation.returncode, 0)
            self.assertIn("exceeds the 100-file limit", validation.stderr)

    def test_new_skill_scaffold_rejects_an_existing_skill(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            result = self.run_command(
                repository,
                sys.executable,
                "scripts/new_skill.py",
                "--name",
                "example-review-skill",
                "--description",
                "Review an artefact when a project assessment is requested.",
                "--category",
                "Productivity",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("already exists", result.stderr)

    def test_install_smoke_orchestrates_an_isolated_plugin_lifecycle(self):
        plugin_id = f"example-review-skill@{install_smoke_test.MARKETPLACE}"
        responses = [
            {"marketplaceName": install_smoke_test.MARKETPLACE},
            {"marketplaces": [{"name": install_smoke_test.MARKETPLACE}]},
            {"available": [{"pluginId": plugin_id}]},
            {"pluginId": plugin_id},
            {
                "installed": [
                    {"pluginId": plugin_id, "installed": True}
                ]
            },
            {"pluginId": plugin_id},
            {"installed": []},
            {"marketplaceName": install_smoke_test.MARKETPLACE},
        ]
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            with (
                mock.patch.object(install_smoke_test, "run", side_effect=responses) as run,
                mock.patch.object(install_smoke_test, "run_synchroniser") as synchroniser,
                mock.patch.object(install_smoke_test, "exercise_content_drift") as drift,
                mock.patch.object(
                    sys,
                    "argv",
                    ["install_smoke_test.py", "--root", str(repository)],
                ),
            ):
                self.assertEqual(install_smoke_test.main(), 0)
        self.assertEqual(run.call_count, len(responses))
        synchroniser.assert_called_once()
        drift.assert_called_once()

    def test_install_smoke_checks_every_marketplace_plugin(self):
        with tempfile.TemporaryDirectory() as directory:
            repository = Path(directory) / "marketplace"
            self.copy_repository(repository)
            marketplace_path = repository / ".agents/plugins/marketplace.json"
            marketplace = json.loads(marketplace_path.read_text(encoding="utf-8"))
            marketplace["plugins"].append(
                {
                    "name": "second-skill",
                    "source": {"source": "local", "path": "./plugins/second-skill"},
                }
            )
            marketplace_path.write_text(json.dumps(marketplace), encoding="utf-8")
            plugin_ids = [
                f"example-review-skill@{install_smoke_test.MARKETPLACE}",
                f"second-skill@{install_smoke_test.MARKETPLACE}",
            ]
            responses: list[object] = [
                {"marketplaceName": install_smoke_test.MARKETPLACE},
                {"marketplaces": [{"name": install_smoke_test.MARKETPLACE}]},
                {"available": [{"pluginId": value} for value in plugin_ids]},
            ]
            for plugin_id in plugin_ids:
                responses.extend(
                    [
                        {"pluginId": plugin_id},
                        {"installed": [{"pluginId": plugin_id, "installed": True}]},
                        {"pluginId": plugin_id},
                        {"installed": []},
                    ]
                )
            responses.append({"marketplaceName": install_smoke_test.MARKETPLACE})
            with (
                mock.patch.object(install_smoke_test, "run", side_effect=responses) as run,
                mock.patch.object(install_smoke_test, "run_synchroniser") as synchroniser,
                mock.patch.object(install_smoke_test, "exercise_content_drift") as drift,
                mock.patch.object(
                    sys,
                    "argv",
                    ["install_smoke_test.py", "--root", str(repository)],
                ),
            ):
                self.assertEqual(install_smoke_test.main(), 0)
            self.assertEqual(run.call_count, len(responses))
            self.assertEqual(synchroniser.call_count, len(plugin_ids))
            self.assertEqual(drift.call_count, len(plugin_ids))


if __name__ == "__main__":
    unittest.main()
