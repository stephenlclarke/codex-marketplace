from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


class SecretCheckTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary_directory.cleanup)
        self.root = Path(self.temporary_directory.name)

    def scanner(self, output: object, returncode: int = 0, record: Path | None = None) -> Path:
        path = self.root / "scanner"
        source = [
            f"#!{sys.executable}",
            "import json",
            "import sys",
        ]
        if record is not None:
            source.extend(
                [
                    "from pathlib import Path",
                    f"Path({str(record)!r}).write_text(json.dumps(sys.argv[1:]))",
                ]
            )
        if isinstance(output, str):
            source.append(f"print({output!r})")
        else:
            source.append(f"print(json.dumps({output!r}))")
        source.append(f"raise SystemExit({returncode})")
        path.write_text("\n".join(source) + "\n", encoding="utf-8")
        path.chmod(0o755)
        return path

    def run_check(self, scanner: Path) -> subprocess.CompletedProcess[str]:
        arguments = (
            sys.executable,
            "scripts/check_secrets.py",
            "--root",
            str(self.root),
            "--scanner",
            str(scanner),
        )
        if os.environ.get("COVERAGE_ACTIVE") == "1":
            arguments = (
                sys.executable,
                "-m",
                "coverage",
                "run",
                "--parallel-mode",
                "--branch",
                "--source=scripts",
                *arguments[1:],
            )
        return subprocess.run(
            arguments,
            cwd=ROOT,
            capture_output=True,
            text=True,
            check=False,
        )

    def test_accepts_repository_without_findings(self) -> None:
        result = self.run_check(self.scanner({"results": {}}))

        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("Secret check passed", result.stdout)

    def test_scans_all_files_and_excludes_dependencies(self) -> None:
        record = self.root / "arguments.json"
        result = self.run_check(self.scanner({"results": {}}, record=record))

        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        command = json.loads(record.read_text(encoding="utf-8"))
        self.assertIn("--all-files", command)
        self.assertIn("--exclude-files", command)
        for name in ("node_modules", ".terraform", "build"):
            self.assertIn(name, command[-1])

    def test_rejects_finding_without_disclosing_value(self) -> None:
        result = self.run_check(
            self.scanner(
                {
                    "results": {
                        "skills/example/SKILL.md": [
                            {
                                "type": "Secret Keyword",
                                "line_number": 12,
                                "value": "do-not-print",
                            }
                        ]
                    }
                }
            )
        )

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("SKILL.md:12 (Secret Keyword)", result.stderr)
        self.assertNotIn("do-not-print", result.stderr)

    def test_rejects_scanner_failure(self) -> None:
        result = self.run_check(self.scanner("scanner failed", returncode=1))

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("detect-secrets failed", result.stderr)

    def test_rejects_invalid_scanner_json(self) -> None:
        result = self.run_check(self.scanner("not-json"))

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("returned invalid JSON", result.stderr)

    def test_rejects_missing_results(self) -> None:
        result = self.run_check(self.scanner({}))

        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing results", result.stderr)


if __name__ == "__main__":
    unittest.main()
