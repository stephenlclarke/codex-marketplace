#!/usr/bin/env python3
"""Fail when detect-secrets finds likely credentials in repository files."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path
from typing import Any


EXCLUDED_FILES = r"(^|/)(\.git|\.venv|\.terraform|node_modules|build|target)/|^(package-lock\.json|Cargo\.lock)$|(^|/)\.coverage|\.tfstate($|\.)|\.tfplan$"


def scan(root: Path, scanner: str) -> dict[str, list[dict[str, Any]]]:
    """Run detect-secrets and return findings grouped by repository path."""

    result = subprocess.run(
        [
            scanner,
            "scan",
            "--all-files",
            "--exclude-secrets",
            # Published SHA-256 of the pinned official Caddy ARM64 archive.
            "^5e377cff994fc9362a6fcf695c53f226cfca3a3ef85bd3a3687cf252d6310165$",
            "--exclude-files",
            EXCLUDED_FILES,
        ],
        cwd=root,
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode:
        raise ValueError(f"detect-secrets failed:\n{result.stdout}{result.stderr}")
    try:
        payload = json.loads(result.stdout)
    except json.JSONDecodeError as error:
        raise ValueError("detect-secrets returned invalid JSON") from error
    findings = payload.get("results") if isinstance(payload, dict) else None
    if not isinstance(findings, dict):
        raise ValueError("detect-secrets output is missing results")
    return findings


def validate_no_secrets(root: Path, scanner: str = "detect-secrets") -> int:
    """Raise for any finding without printing the possible secret value."""

    findings = scan(root.resolve(), scanner)
    locations = [
        f"{path}:{finding.get('line_number', '?')} ({finding.get('type', 'possible secret')})"
        for path, path_findings in sorted(findings.items())
        for finding in path_findings
        if isinstance(finding, dict)
    ]
    if locations:
        raise ValueError("possible secrets found: " + ", ".join(locations))
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--scanner", default="detect-secrets")
    arguments = parser.parse_args()
    try:
        validate_no_secrets(arguments.root, arguments.scanner)
    except (OSError, ValueError) as error:
        print(f"SECRET CHECK FAILED: {error}", file=sys.stderr)
        return 1
    print("Secret check passed: no likely credentials found")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
