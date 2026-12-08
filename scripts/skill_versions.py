#!/usr/bin/env python3
"""Read immutable semantic versions from per-skill Git tags."""

from __future__ import annotations

import re
import subprocess


SEMVER = re.compile(r"^(\d+)\.(\d+)\.(\d+)$")
SKILL_TAG = re.compile(
    r"^skill/(?P<identifier>[a-z0-9]+(?:-[a-z0-9]+)*)/v"
    r"(?P<version>\d+\.\d+\.\d+)$"
)


def tagged_skill_versions() -> dict[str, str]:
    """Return the highest tagged release for every skill identifier."""
    result = subprocess.run(
        ["git", "tag", "--list", "skill/*/v*"],
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode:
        raise ValueError(f"cannot read skill release tags: {result.stderr.strip()}")
    versions: dict[str, tuple[tuple[int, int, int], str]] = {}
    for tag in result.stdout.splitlines():
        match = SKILL_TAG.fullmatch(tag)
        if match is None:
            raise ValueError(f"invalid skill release tag: {tag}")
        version = match.group("version")
        parsed = tuple(int(part) for part in version.split("."))
        identifier = match.group("identifier")
        if identifier not in versions or parsed > versions[identifier][0]:
            versions[identifier] = (parsed, version)
    return {identifier: value[1] for identifier, value in versions.items()}


def latest_tagged_version(identifier: str) -> str | None:
    """Return the highest release version previously tagged for a skill."""
    result = subprocess.run(
        ["git", "tag", "--list", f"skill/{identifier}/v*"],
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode:
        raise ValueError(f"cannot read release tags for {identifier}: {result.stderr.strip()}")
    versions: list[tuple[tuple[int, int, int], str]] = []
    for tag in result.stdout.splitlines():
        prefix = f"skill/{identifier}/v"
        version = tag.removeprefix(prefix)
        match = SEMVER.fullmatch(version)
        if match is None:
            raise ValueError(f"invalid release tag for {identifier}: {tag}")
        versions.append((tuple(int(part) for part in match.groups()), version))
    return max(versions)[1] if versions else None
