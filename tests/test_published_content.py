"""Check package comparisons against real immutable Git snapshots."""

from pathlib import Path
import stat
import sys
import tempfile
import unittest


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from published_content import git, package_changed


class PublishedContentTests(unittest.TestCase):
    def setUp(self) -> None:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.package = self.root / "plugins/example"
        self.package.mkdir(parents=True)
        self.file = self.package / "plugin.json"
        self.file.write_text('{"version":"1.0.0"}\n')
        for args in (
            ("init", "-b", "main"),
            ("config", "user.name", "Package tests"),
            ("config", "user.email", "tests@example.test"),
            ("config", "tag.gpgSign", "false"),
            ("add", "."),
            ("commit", "-m", "chore: seed package"),
            ("tag", "skill/example/v1.0.0"),
        ):
            git(self.root, *args)

    def changed(self) -> bool:
        return package_changed(self.root, "example", "1.0.0")

    def test_unchanged_package_ignores_repository_only_changes(self) -> None:
        (self.root / "README.md").write_text("Updated documentation\n")
        self.assertFalse(self.changed())

    def test_detects_bytes_additions_removals_and_executable_modes(self) -> None:
        original = self.file.read_bytes()
        self.file.write_bytes(original + b"\n")
        self.assertTrue(self.changed())
        self.file.write_bytes(original)
        added = self.package / "notes with spaces.md"
        added.write_text("Additional content\n")
        self.assertTrue(self.changed())
        added.unlink()
        self.file.chmod(self.file.stat().st_mode | stat.S_IXUSR)
        self.assertTrue(self.changed())
        self.file.chmod(self.file.stat().st_mode & ~stat.S_IXUSR)
        self.assertFalse(self.changed())
        self.file.unlink()
        self.assertTrue(self.changed())

    def test_missing_or_empty_release_snapshot_fails_closed(self) -> None:
        with self.assertRaises(ValueError):
            package_changed(self.root, "example", "9.9.9")
        git(self.root, "tag", "skill/missing/v1.0.0")
        with self.assertRaisesRegex(ValueError, "no published package"):
            package_changed(self.root, "missing", "1.0.0")

    def test_generated_links_and_published_submodules_are_rejected(self) -> None:
        link = self.package / "linked"
        link.symlink_to(self.file)
        with self.assertRaisesRegex(ValueError, "non-file"):
            self.changed()
        link.unlink()
        head = git(self.root, "rev-parse", "HEAD").strip()
        git(self.root, "update-index", "--add", "--cacheinfo", f"160000,{head},plugins/example/submodule")
        git(self.root, "commit", "-m", "chore: add invalid package entry")
        git(self.root, "tag", "skill/example/v1.0.1")
        with self.assertRaisesRegex(ValueError, "non-file"):
            package_changed(self.root, "example", "1.0.1")
