#!/usr/bin/env python3
"""Generate and install-test the current source as an isolated candidate marketplace."""

from __future__ import annotations

import argparse
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from native_marketplace import PLUGINS_ROOT, ROOT, discover_skills


IGNORED_ROOT_NAMES = {
    ".coverage",
    ".git",
    ".venv",
    "__pycache__",
    "node_modules",
    "build",
    "target",
}


def ignored(_directory: str, names: list[str]) -> set[str]:
    directory = Path(_directory).resolve()
    if directory == ROOT.resolve():
        return {name for name in names if name in IGNORED_ROOT_NAMES or name.startswith(".coverage.")}
    if directory.is_relative_to(PLUGINS_ROOT.resolve()):
        relative = directory.relative_to(PLUGINS_ROOT.resolve())
        if len(relative.parts) >= 2 and relative.parts[1] == "skills":
            return set()
    return {
        name for name in names
        if name in {"__pycache__", ".terraform"}
        or ".tfstate" in name or name.endswith(".tfplan")
    }


def run(root: Path, *arguments: str) -> None:
    result = subprocess.run(arguments, cwd=root, capture_output=True, text=True, check=False)
    if result.returncode:
        raise ValueError(result.stdout + result.stderr)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--codex", default="codex")
    arguments = parser.parse_args()
    try:
        skills = discover_skills()
        codex = Path(arguments.codex)
        if codex.parent != Path("."):
            codex = codex.resolve()

        with tempfile.TemporaryDirectory(prefix="marketplace-candidate-") as directory:
            candidate = Path(directory) / "marketplace"
            shutil.copytree(ROOT, candidate, symlinks=True, ignore=ignored)
            run(
                candidate,
                sys.executable,
                "scripts/prepare_release.py",
                "--bootstrap",
                "--apply",
            )
            run(candidate, sys.executable, "scripts/validate.py")
            run(candidate, sys.executable, "scripts/validate_plugin_contract.py")
            run(
                candidate,
                sys.executable,
                "scripts/install_smoke_test.py",
                "--root",
                str(candidate),
                "--codex",
                str(codex),
            )
        print(f"Candidate check passed: {len(skills)} skill(s) generated and install-tested")
        return 0
    except (OSError, ValueError) as error:
        print(f"CANDIDATE CHECK FAILED: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
