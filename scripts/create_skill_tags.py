#!/usr/bin/env python3
"""Create local annotated Git tags for CI/CD-generated skill versions."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path


def git(*arguments: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(["git", *arguments], capture_output=True, text=True)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("plan", type=Path)
    parser.add_argument("--output", type=Path)
    arguments = parser.parse_args()
    updated = json.loads(arguments.plan.read_text(encoding="utf-8")).get("updated", {})
    tags: list[str] = []
    for identifier, version in sorted(updated.items()):
        tag = f"skill/{identifier}/v{version}"
        existing = git("rev-parse", "-q", "--verify", f"refs/tags/{tag}")
        if existing.returncode == 0:
            target = git("rev-list", "-n", "1", tag)
            head = git("rev-parse", "HEAD")
            if target.stdout.strip() != head.stdout.strip():
                print(f"TAGGING FAILED: existing tag points elsewhere: {tag}", file=sys.stderr)
                return 1
        else:
            result = git("-c", "tag.gpgSign=false", "tag", "-a", tag, "-m", f"Skill release {tag}")
            if result.returncode:
                print(f"TAGGING FAILED: {result.stderr}", file=sys.stderr)
                return 1
        tags.append(tag)
    if arguments.output is not None:
        arguments.output.write_text("\n".join(tags) + ("\n" if tags else ""), encoding="utf-8")
    print(f"Created or verified {len(tags)} individual skill tag(s)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
