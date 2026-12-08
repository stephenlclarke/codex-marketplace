from __future__ import annotations

import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock


ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

import skill_payloads  # noqa: E402


class SkillPayloadTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary_directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary_directory.cleanup)
        self.root = Path(self.temporary_directory.name)
        self.skill = self.root / "plugins/weather/skills/weather"
        self.skill.mkdir(parents=True)

    def write(self, name: str, contents: str) -> Path:
        path = self.skill / "scripts" / name
        path.parent.mkdir(exist_ok=True)
        path.write_text(contents, encoding="utf-8")
        return path

    def test_accepts_valid_python_without_writing_bytecode(self) -> None:
        self.write("weather.py", "def current_weather():\n    return 'clear'\n")

        checked = skill_payloads.validate_skill_payloads([self.skill], self.root)

        self.assertEqual(checked, 1)
        self.assertFalse(next(self.skill.rglob("__pycache__"), None))

    def test_rejects_invalid_python_with_a_safe_location(self) -> None:
        self.write("weather.py", "def current_weather(:\n    return 'clear'\n")

        with self.assertRaisesRegex(
            ValueError,
            r"plugins/weather/skills/weather/scripts/weather.py failed Python syntax validation line 1",
        ):
            skill_payloads.validate_skill_payloads([self.skill], self.root)

    def test_runs_external_syntax_checkers_without_executing_scripts(self) -> None:
        files = (
            self.write("weather.sh", "echo weather\n"),
            self.write("weather.mjs", "export const weather = 'clear';\n"),
            self.write("weather.ps1", "Write-Output 'clear'\n"),
        )
        completed = subprocess.CompletedProcess([], 0, "", "")

        with (
            mock.patch.object(skill_payloads.shutil, "which", side_effect=lambda tool: f"/tools/{tool}"),
            mock.patch.object(skill_payloads.subprocess, "run", return_value=completed) as run,
        ):
            checked = skill_payloads.validate_skill_payloads([self.skill], self.root)

        self.assertEqual(checked, 3)
        checked_paths = {Path(call.args[0][-1]) for call in run.call_args_list}
        self.assertEqual(checked_paths, set(files))
        self.assertTrue(all(call.kwargs["check"] is False for call in run.call_args_list))

    def test_rejects_missing_external_checker(self) -> None:
        self.write("weather.ps1", "Write-Output 'clear'\n")

        with (
            mock.patch.object(skill_payloads.shutil, "which", return_value=None),
            self.assertRaisesRegex(ValueError, "requires pwsh"),
        ):
            skill_payloads.validate_skill_payloads([self.skill], self.root)

    def test_rejects_external_syntax_failure_without_echoing_output(self) -> None:
        self.write("weather.js", "const credential = 'do-not-print'\n")
        completed = subprocess.CompletedProcess([], 1, "", "do-not-print")

        with (
            mock.patch.object(skill_payloads.shutil, "which", return_value="/tools/node"),
            mock.patch.object(skill_payloads.subprocess, "run", return_value=completed),
            self.assertRaisesRegex(ValueError, "failed node --check syntax validation") as error,
        ):
            skill_payloads.validate_skill_payloads([self.skill], self.root)

        self.assertNotIn("do-not-print", str(error.exception))

    def test_real_bash_and_node_checkers_reject_invalid_syntax(self) -> None:
        cases = (
            ("weather.sh", "if then\n", "failed bash -n syntax validation"),
            ("weather.mjs", "export const weather = ;\n", "failed node --check syntax validation"),
        )
        for name, contents, message in cases:
            with self.subTest(name=name):
                path = self.write(name, contents)
                with self.assertRaisesRegex(ValueError, message):
                    skill_payloads.validate_skill_payloads([self.skill], self.root)
                path.unlink()

    @unittest.skipUnless(shutil.which("pwsh"), "PowerShell is not installed")
    def test_real_powershell_parser_accepts_files_without_executing_them(self) -> None:
        marker = self.root / "must-not-exist.txt"
        cases = (
            ("weather's check.ps1", f"[IO.File]::WriteAllText('{marker}', 'executed')\n"),
            ("weather module.psm1", "function Get-Weather { 'clear' }\n"),
            ("weather data.psd1", "@{ Condition = 'clear' }\n"),
        )
        for name, contents in cases:
            with self.subTest(name=name):
                path = self.write(name, contents)
                self.assertEqual(
                    skill_payloads.validate_skill_payloads([self.skill], self.root), 1,
                )
                self.assertFalse(marker.exists())
                path.unlink()

    @unittest.skipUnless(shutil.which("pwsh"), "PowerShell is not installed")
    def test_real_powershell_parser_rejects_invalid_syntax(self) -> None:
        self.write("weather.ps1", "function Get-Weather {\n")

        with self.assertRaisesRegex(ValueError, "failed PowerShell parser syntax validation"):
            skill_payloads.validate_skill_payloads([self.skill], self.root)

    def test_reports_external_checker_start_failure(self) -> None:
        self.write("weather.sh", "echo weather\n")

        with (
            mock.patch.object(skill_payloads.shutil, "which", return_value="/tools/bash"),
            mock.patch.object(skill_payloads.subprocess, "run", side_effect=OSError("unavailable")),
            self.assertRaisesRegex(ValueError, "could not run bash -n"),
        ):
            skill_payloads.validate_skill_payloads([self.skill], self.root)

    def test_ignores_non_script_assets(self) -> None:
        self.write("weather.json", '{"condition": "clear"}\n')

        self.assertEqual(
            skill_payloads.validate_skill_payloads([self.skill], self.root),
            0,
        )

    def test_rejects_known_unsupported_script_format(self) -> None:
        self.write("weather.ts", "export const weather = 'clear';\n")

        with self.assertRaisesRegex(ValueError, r"unsupported script format \.ts"):
            skill_payloads.validate_skill_payloads([self.skill], self.root)

    def test_rejects_unsupported_shebang_on_supported_suffix(self) -> None:
        self.write("weather.sh", '#!/usr/bin/env ruby\nputs "clear"\n')

        with self.assertRaisesRegex(ValueError, "unsupported shebang interpreter ruby"):
            skill_payloads.validate_skill_payloads([self.skill], self.root)

    def test_rejects_unsupported_env_shebang_arguments(self) -> None:
        cases = (
            ("weather.sh", "#!/usr/bin/env -S -u bash ruby\nputs 'clear'\n"),
            ("weather.py", "#!/usr/bin/env python3 -u\nprint('clear')\n"),
        )
        for name, contents in cases:
            with self.subTest(name=name):
                path = self.write(name, contents)
                with self.assertRaisesRegex(ValueError, "unsupported env shebang arguments"):
                    skill_payloads.validate_skill_payloads([self.skill], self.root)
                path.unlink()

        self.write("weather.py", "#!/usr/bin/python3 -u -E\nprint('clear')\n")
        with self.assertRaisesRegex(ValueError, "unsupported shebang arguments"):
            skill_payloads.validate_skill_payloads([self.skill], self.root)

        quoted_cases = (
            '#!/usr/bin/env "python3"\nprint("clear")\n',
            '#!"/usr/bin/python3"\nprint("clear")\n',
        )
        for contents in quoted_cases:
            with self.subTest(contents=contents):
                path = self.write("weather.py", contents)
                with self.assertRaisesRegex(ValueError, "unsupported shebang quoting"):
                    skill_payloads.validate_skill_payloads([self.skill], self.root)
                path.unlink()

        invalid_cases = (
            (
                "#!/definitely/missing/python3\nprint('clear')\n",
                "unsupported direct interpreter path",
            ),
            (
                "#!/definitely/missing/env python3\nprint('clear')\n",
                "unsupported env path",
            ),
            (
                "#!/usr/bin/env ../python3\nprint('clear')\n",
                "unsupported env shebang arguments",
            ),
            (
                "#!/usr/bin/env python3\r\nprint('clear')\r\n",
                "CRLF shebang",
            ),
            (
                "#!/usr/bin/env\vpython3\nprint('clear')\n",
                "unsupported shebang whitespace or control characters",
            ),
        )
        for contents, message in invalid_cases:
            with self.subTest(message=message):
                path = self.write("weather.py", contents)
                with self.assertRaisesRegex(ValueError, message):
                    skill_payloads.validate_skill_payloads([self.skill], self.root)
                path.unlink()

    def test_accepts_matching_shebang_on_supported_suffix(self) -> None:
        script = self.write("weather.sh", "#!/usr/bin/env bash\nprintf 'clear\\n'\n")
        script.chmod(script.stat().st_mode | stat.S_IXUSR)

        self.assertEqual(
            skill_payloads.validate_skill_payloads([self.skill], self.root),
            1,
        )

    def test_uses_the_shell_declared_by_the_shebang(self) -> None:
        shell_script = self.write("portable.sh", "#!/bin/sh\nprintf 'clear\\n'\n")
        bash_script = self.write("bash.sh", "#!/usr/bin/env bash\nprintf 'clear\\n'\n")
        completed = subprocess.CompletedProcess([], 0, "", "")

        with (
            mock.patch.object(skill_payloads.shutil, "which", side_effect=lambda tool: f"/tools/{tool}"),
            mock.patch.object(skill_payloads.subprocess, "run", return_value=completed) as run,
        ):
            skill_payloads.validate_skill_payloads([self.skill], self.root)

        commands = {Path(call.args[0][-1]): call.args[0][0:2] for call in run.call_args_list}
        self.assertEqual(commands[shell_script], ("/tools/sh", "-n"))
        self.assertEqual(commands[bash_script], ("/tools/bash", "-n"))

    def test_rejects_unknown_executable_and_shebang_files(self) -> None:
        executable = self.write("weather.tool", "weather\n")
        executable.chmod(executable.stat().st_mode | stat.S_IXUSR)
        with self.assertRaisesRegex(ValueError, "unsupported executable file"):
            skill_payloads.validate_skill_payloads([self.skill], self.root)

        executable.unlink()
        self.write("weather.tool", "#!/usr/bin/env ruby\nputs 'clear'\n")
        with self.assertRaisesRegex(ValueError, "unsupported executable file"):
            skill_payloads.validate_skill_payloads([self.skill], self.root)

        (self.skill / "scripts/weather.tool").unlink()
        executable = self.write("weather.py", "print('clear')\n")
        executable.chmod(executable.stat().st_mode | stat.S_IXUSR)
        with self.assertRaisesRegex(ValueError, "executable but has no shebang"):
            skill_payloads.validate_skill_payloads([self.skill], self.root)


if __name__ == "__main__":
    unittest.main()
