"""Safely syntax-check executable files bundled with marketplace skills."""

from __future__ import annotations

import re
import shutil
import stat
import subprocess
from collections.abc import Iterable
from pathlib import Path

POWERSHELL_PARSE_ARGUMENTS = (
    "-NoLogo",
    "-NoProfile",
    "-NonInteractive",
    "-File",
    str(Path(__file__).with_name("check_powershell_syntax.ps1")),
)

NODE_CHECK_LABEL = "node --check"
POWERSHELL_CHECK_LABEL = "PowerShell parser"

EXTERNAL_CHECKERS: dict[str, tuple[str, tuple[str, ...], str]] = {
    ".bash": ("bash", ("-n",), "bash -n"),
    ".cjs": ("node", ("--check",), NODE_CHECK_LABEL),
    ".js": ("node", ("--check",), NODE_CHECK_LABEL),
    ".mjs": ("node", ("--check",), NODE_CHECK_LABEL),
    ".ps1": (
        "pwsh",
        POWERSHELL_PARSE_ARGUMENTS,
        POWERSHELL_CHECK_LABEL,
    ),
    ".psd1": (
        "pwsh",
        POWERSHELL_PARSE_ARGUMENTS,
        POWERSHELL_CHECK_LABEL,
    ),
    ".psm1": (
        "pwsh",
        POWERSHELL_PARSE_ARGUMENTS,
        POWERSHELL_CHECK_LABEL,
    ),
    ".sh": ("bash", ("-n",), "bash -n"),
}
POSIX_SH_CHECKER = ("sh", ("-n",), "sh -n")

UNSUPPORTED_SCRIPT_SUFFIXES = {
    ".bat",
    ".cmd",
    ".command",
    ".cs",
    ".fish",
    ".fs",
    ".go",
    ".java",
    ".jsx",
    ".ksh",
    ".kt",
    ".lua",
    ".php",
    ".pl",
    ".r",
    ".rb",
    ".rs",
    ".swift",
    ".ts",
    ".tsx",
    ".zsh",
}
SUPPORTED_SCRIPT_LABEL = "Python, PowerShell, Bash/sh and JavaScript"
SHEBANG_INTERPRETERS = {
    ".bash": {"bash"},
    ".cjs": {"node", "nodejs"},
    ".js": {"node", "nodejs"},
    ".mjs": {"node", "nodejs"},
    ".ps1": {"powershell", "pwsh"},
    ".psd1": {"powershell", "pwsh"},
    ".psm1": {"powershell", "pwsh"},
    ".py": {"python", "python3"},
    ".pyi": {"python", "python3"},
    ".sh": {"bash", "sh"},
}
ENV_SHEBANG_PATHS = {"/bin/env", "/usr/bin/env"}
DIRECT_SHEBANG_PATHS = {
    "/bin/bash",
    "/bin/sh",
    "/usr/bin/bash",
    "/usr/bin/node",
    "/usr/bin/nodejs",
    "/usr/bin/powershell",
    "/usr/bin/pwsh",
    "/usr/bin/python",
    "/usr/bin/python3",
    "/usr/bin/sh",
}


def _relative(path: Path, root: Path) -> Path:
    try:
        return path.relative_to(root)
    except ValueError:
        return path


def _validate_python(path: Path, root: Path) -> None:
    try:
        compile(path.read_bytes(), str(path), "exec")
    except (OSError, SyntaxError) as error:
        detail = error.msg if isinstance(error, SyntaxError) else str(error)
        line = (
            f" line {error.lineno}"
            if isinstance(error, SyntaxError) and error.lineno
            else ""
        )
        raise ValueError(
            f"{_relative(path, root)} failed Python syntax validation{line}: {detail}"
        ) from error


def _validate_external(
    path: Path, root: Path, checker: tuple[str, tuple[str, ...], str]
) -> None:
    tool, arguments, label = checker
    executable = shutil.which(tool)
    if executable is None:
        raise ValueError(
            f"{_relative(path, root)} requires {tool} for {label} syntax validation"
        )
    try:
        result = subprocess.run(
            (executable, *arguments, str(path)),
            cwd=root,
            capture_output=True,
            text=True,
            check=False,
        )
    except OSError as error:
        raise ValueError(
            f"{_relative(path, root)} could not run {label} syntax validation: {error}"
        ) from error
    if result.returncode:
        raise ValueError(
            f"{_relative(path, root)} failed {label} syntax validation; "
            f"run {label} against that file for details"
        )


def _parse_interpreter(arguments: list[str], path: Path, root: Path) -> str:
    interpreter_path = arguments[0]
    interpreter = Path(interpreter_path).name.lower()
    if interpreter != "env":
        if len(arguments) != 1:
            raise ValueError(
                f"{_relative(path, root)} uses unsupported shebang arguments; "
                f"use #!{arguments[0]}"
            )
        if interpreter_path not in DIRECT_SHEBANG_PATHS:
            raise ValueError(
                f"{_relative(path, root)} uses unsupported direct interpreter path "
                f"{interpreter_path}; use #!/usr/bin/env {interpreter}"
            )
        return interpreter
    if interpreter_path not in ENV_SHEBANG_PATHS:
        raise ValueError(
            f"{_relative(path, root)} uses unsupported env path {interpreter_path}; "
            "use #!/usr/bin/env <interpreter>"
        )
    env_arguments = arguments[1:]
    if not env_arguments:
        raise ValueError(f"{_relative(path, root)} has an invalid env shebang")
    if (
        len(env_arguments) != 1
        or env_arguments[0].startswith("-")
        or "=" in env_arguments[0]
        or re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._+-]*", env_arguments[0]) is None
    ):
        raise ValueError(
            f"{_relative(path, root)} uses unsupported env shebang arguments; "
            "use #!/usr/bin/env <interpreter>"
        )
    return Path(env_arguments[0]).name.lower()


def _shebang_interpreter(path: Path, root: Path) -> str | None:
    try:
        with path.open("rb") as source:
            first_line = source.readline(512)
    except OSError as error:
        raise ValueError(
            f"{_relative(path, root)} could not be inspected: {error}"
        ) from error
    if not first_line.startswith(b"#!"):
        return None
    if b"\r" in first_line:
        raise ValueError(
            f"{_relative(path, root)} uses a CRLF shebang; use an LF line ending"
        )
    try:
        shebang = first_line[2:].decode("utf-8").removesuffix("\n")
    except UnicodeDecodeError as error:
        raise ValueError(f"{_relative(path, root)} has an invalid shebang") from error
    if any(
        (character.isspace() and character not in " \t")
        or (ord(character) < 32 and character != "\t")
        for character in shebang
    ):
        raise ValueError(
            f"{_relative(path, root)} uses unsupported shebang whitespace or control characters"
        )
    shebang = shebang.strip(" \t")
    if any(character in shebang for character in "'\"\\"):
        raise ValueError(
            f"{_relative(path, root)} uses unsupported shebang quoting; "
            "use a literal interpreter path"
        )
    arguments = shebang.split()
    if not arguments:
        raise ValueError(f"{_relative(path, root)} has an invalid shebang")

    return _parse_interpreter(arguments, path, root)


def _supported_shebang(suffix: str, interpreter: str) -> bool:
    if suffix in {".py", ".pyi"}:
        return re.fullmatch(r"python(?:3(?:\.\d+)?)?", interpreter) is not None
    return interpreter in SHEBANG_INTERPRETERS[suffix]


def _external_checker(
    suffix: str,
    shebang_interpreter: str | None,
) -> tuple[str, tuple[str, ...], str]:
    if suffix == ".sh" and shebang_interpreter == "sh":
        return POSIX_SH_CHECKER
    return EXTERNAL_CHECKERS[suffix]


def _validate_payload_shebang(
    path: Path,
    root: Path,
    suffix: str,
    executable: bool,
    shebang_interpreter: str | None,
    allowed_interpreters: set[str] | None,
) -> None:
    if executable and allowed_interpreters is not None and shebang_interpreter is None:
        raise ValueError(
            f"{_relative(path, root)} is executable but has no shebang; "
            "add a matching shebang or remove the executable mode"
        )
    if (
        shebang_interpreter is not None
        and allowed_interpreters is not None
        and not _supported_shebang(suffix, shebang_interpreter)
    ):
        raise ValueError(
            f"{_relative(path, root)} declares unsupported shebang interpreter "
            f"{shebang_interpreter}; expected one of "
            + ", ".join(sorted(allowed_interpreters))
        )


def _validate_payload(path: Path, root: Path) -> int:
    checked = 0
    suffix = path.suffix.lower()
    shebang_interpreter = _shebang_interpreter(path, root)
    allowed_interpreters = SHEBANG_INTERPRETERS.get(suffix)
    try:
        executable = bool(
            path.stat().st_mode & (stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
        )
    except OSError as error:
        raise ValueError(
            f"{_relative(path, root)} could not be inspected: {error}"
        ) from error
    _validate_payload_shebang(
        path, root, suffix, executable, shebang_interpreter, allowed_interpreters
    )
    if suffix in {".py", ".pyi"}:
        _validate_python(path, root)
        checked += 1
    elif suffix in EXTERNAL_CHECKERS:
        _validate_external(
            path,
            root,
            _external_checker(suffix, shebang_interpreter),
        )
        checked += 1
    elif suffix in UNSUPPORTED_SCRIPT_SUFFIXES:
        raise ValueError(
            f"{_relative(path, root)} uses unsupported script format {suffix}; "
            f"supported syntax-checked scripts are {SUPPORTED_SCRIPT_LABEL}"
        )
    else:
        if shebang_interpreter is not None or executable:
            raise ValueError(
                f"{_relative(path, root)} is an unsupported executable file; "
                f"supported syntax-checked scripts are {SUPPORTED_SCRIPT_LABEL}"
            )
    return checked


def validate_skill_payloads(skill_roots: Iterable[Path], root: Path) -> int:
    """Validate supported scripts and reject executable formats CI cannot inspect."""
    checked = 0
    for skill_root in skill_roots:
        for path in sorted(skill_root.rglob("*")):
            if not path.is_file() or path.is_symlink():
                continue
            checked += _validate_payload(path, root)
    return checked
