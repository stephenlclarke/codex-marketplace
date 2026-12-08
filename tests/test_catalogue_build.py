"""Check that deployment exports use strict validation and preserve source."""

import json
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))

import build_catalogue
import build_deployment


class CatalogueBuildTests(unittest.TestCase):
    def test_publication_requires_explicit_full_skill_licensing_and_bounded_icons(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            skill = root / "SKILL.md"
            skill.write_text("---\nname: example\n---\nInstructions")
            with self.assertRaises(ValueError):
                build_catalogue.publication_metadata(root)
            skill.write_text("---\nname: example\nlicense: MIT\n---\nInstructions")
            with self.assertRaises(ValueError):
                build_catalogue.publication_metadata(root)
            licence = root / "LICENSE"
            licence.write_text("short")
            with self.assertRaises(ValueError):
                build_catalogue.publication_metadata(root)
            licence.write_text("Supplied licence text " * 10)
            assets = root / "assets"
            assets.mkdir()
            icon = assets / "icon.png"
            icon.write_bytes(b"example icon")
            metadata = build_catalogue.publication_metadata(root)
            self.assertTrue(metadata["icon"].startswith("data:image/png;base64,"))
            icon.write_bytes(b"a" * (2 * 1024 * 1024 + 1))
            with self.assertRaises(ValueError):
                build_catalogue.publication_metadata(root)

    def test_export_checks_release_before_reading_and_writes_exact_content(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            instructions = "---\nname: review\nlicense: MIT\n---\nChecked instructions"
            (root / "SKILL.md").write_text(instructions)
            (root / "LICENSE").write_text("Licence text " * 20)
            skill = SimpleNamespace(description="A useful workflow", path=root)
            with (
                mock.patch.object(build_catalogue.subprocess, "run") as validate,
                mock.patch.object(build_catalogue, "discover_skills", return_value={"review": skill}),
                mock.patch.object(build_catalogue, "plugin_version", return_value="1.2.3"),
            ):
                output = root / "output/catalogue.json"
                build_catalogue.build(output)
            validate.assert_called_once_with(
                [build_catalogue.sys.executable, "scripts/validate.py"], check=True,
            )
            self.assertEqual(json.loads(output.read_text())["review"], {
                "name": "review", "description": "A useful workflow",
                "version": "1.2.3", "instructions": instructions,
                "licence": {"identifier": "MIT", "text": "Licence text " * 20},
            })

    def test_initial_build_copies_only_the_validated_catalogue_back(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "README.md").write_text("Source stays unchanged")

            def generate(candidate: Path, *arguments: str) -> None:
                if "scripts/build_catalogue.py" in arguments:
                    (candidate / "build").mkdir()
                    (candidate / "build/catalogue.json").write_text('{}\n')

            with (
                mock.patch.object(build_deployment, "ROOT", root),
                mock.patch.object(build_deployment, "run", side_effect=generate) as run,
            ):
                build_deployment.main()
            self.assertEqual(run.call_count, 2)
            self.assertEqual((root / "build/catalogue.json").read_text(), '{}\n')
            self.assertEqual((root / "README.md").read_text(), "Source stays unchanged")
            self.assertFalse((root / "plugins").exists())
