#!/usr/bin/env python3
"""Generate native Codex plugins and versions from merged skill commits."""

from __future__ import annotations

import argparse
import json
import sys
from collections.abc import Iterable
from pathlib import Path

from conventional_commits import (
    changed_skill_ids,
    commit_message,
    commits_between,
    parse,
    version_bump,
)
from native_marketplace import ROOT, discover_skills, generate_plugins, plugin_version
from published_content import package_changed
from skill_versions import latest_tagged_version, tagged_skill_versions

RANK = {"patch": 1, "minor": 2, "major": 3}


def bump(version: str | None, change: str) -> str:
    if version is None:
        if change == "patch":
            raise ValueError(
                "a new skill requires a feat commit for its initial 1.0.0 release"
            )
        return "1.0.0"
    major, minor, patch = (int(part) for part in version.split("."))
    if change == "major":
        return f"{major + 1}.0.0"
    if change == "minor":
        return f"{major}.{minor + 1}.0"
    return f"{major}.{minor}.{patch + 1}"


def plan(base: str, head: str) -> dict[str, str]:
    planned: dict[str, str] = {}
    for commit_id in commits_between(base, head):
        skill_ids = changed_skill_ids(commit_id)
        if not skill_ids:
            continue
        conventional = parse(commit_message(commit_id))
        if conventional is None or len(skill_ids) != 1:
            raise ValueError(f"cannot calculate a release from commit {commit_id[:12]}")
        identifier = next(iter(skill_ids))
        if conventional.scope != identifier:
            raise ValueError(
                f"commit {commit_id[:12]} does not use scope ({identifier})"
            )
        change = version_bump(conventional)
        if change is None:
            raise ValueError(
                f"commit {commit_id[:12]} does not request a semantic version bump"
            )
        if identifier not in planned or RANK[change] > RANK[planned[identifier]]:
            planned[identifier] = change
    return planned


def _published_versions(
    skills: Iterable[str], tag_versions_only: bool
) -> tuple[dict[str, str | None], dict[str, str]]:
    versions: dict[str, str | None] = {}
    tagged_versions: dict[str, str] = {}
    for identifier in skills:
        manifest_version = None if tag_versions_only else plugin_version(identifier)
        tagged_version = latest_tagged_version(identifier)
        if tagged_version is not None:
            tagged_versions[identifier] = tagged_version
        if manifest_version is not None and tagged_version is not None:
            if manifest_version != tagged_version:
                raise ValueError(
                    f"published version mismatch for {identifier}: "
                    f"plugin is {manifest_version}, latest tag is {tagged_version}"
                )
        versions[identifier] = manifest_version or tagged_version
    return versions, tagged_versions


def apply(
    releases: dict[str, str], *, tag_versions_only: bool = False
) -> tuple[dict[str, str], list[str]]:
    skills = discover_skills()
    versions, tagged_versions = _published_versions(skills, tag_versions_only)
    updated: dict[str, str] = {}
    removed = sorted(set(releases) - set(skills))
    for identifier in removed:
        if releases[identifier] != "major":
            raise ValueError(f"removing {identifier} requires a breaking change")
    for identifier, change in releases.items():
        if identifier in removed:
            continue
        if identifier not in skills:
            raise ValueError(
                f"commit declares a skill absent from source: {identifier}"
            )
        updated[identifier] = bump(versions[identifier], change)
        versions[identifier] = updated[identifier]
    missing = [
        identifier for identifier, version in versions.items() if version is None
    ]
    if missing:
        raise ValueError(
            f"new skills require one feat commit each: {', '.join(sorted(missing))}"
        )
    historical_versions = tagged_skill_versions()
    deprecated_versions = {
        identifier: version
        for identifier, version in historical_versions.items()
        if identifier not in skills
    }
    resolved = {
        identifier: version
        for identifier, version in versions.items()
        if version is not None
    }
    generate_plugins(resolved, deprecated_versions)
    generated_updates = {
        identifier: bump(version, "patch")
        for identifier, version in tagged_versions.items()
        if identifier not in updated and package_changed(ROOT, identifier, version)
    }
    if generated_updates:
        updated.update(generated_updates)
        resolved.update(generated_updates)
        generate_plugins(resolved, deprecated_versions)
    return updated, removed


def bootstrap() -> dict[str, str]:
    skills = discover_skills()
    versions = {
        identifier: plugin_version(identifier) or "1.0.0" for identifier in skills
    }
    generate_plugins(versions, {})
    return versions


def _print_result(
    arguments: argparse.Namespace,
    releases: dict[str, str],
    updated: dict[str, str],
    removed: list[str],
) -> None:
    if arguments.bootstrap:
        print(f"Initialised {len(updated)} skill release(s)")
    elif not releases and not updated:
        print("No releasable skill commits found")
    else:
        for identifier in sorted(set(releases) | set(updated)):
            change = releases.get(identifier, "generated content")
            result = (
                "removed"
                if identifier in removed
                else updated.get(identifier, "planned")
            )
            print(f"{identifier}: {change} -> {result}")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("base", nargs="?")
    parser.add_argument("head", nargs="?")
    parser.add_argument("--apply", action="store_true")
    parser.add_argument("--bootstrap", action="store_true")
    parser.add_argument(
        "--tag-versions-only",
        action="store_true",
        help="derive published versions only from immutable release tags",
    )
    parser.add_argument("--output", type=Path)
    arguments = parser.parse_args()
    try:
        if arguments.bootstrap and (
            arguments.base is not None or arguments.head is not None
        ):
            raise ValueError("--bootstrap cannot be combined with a commit range")
        if not arguments.bootstrap and (
            arguments.base is None or arguments.head is None
        ):
            raise ValueError("provide BASE HEAD or use --bootstrap")
        releases = {} if arguments.bootstrap else plan(arguments.base, arguments.head)
        updated: dict[str, str] = {}
        removed: list[str] = []
        if arguments.apply and arguments.bootstrap:
            updated = bootstrap()
        elif arguments.apply:
            updated, removed = apply(
                releases,
                tag_versions_only=arguments.tag_versions_only,
            )
        if arguments.output is not None:
            arguments.output.write_text(
                json.dumps(
                    {
                        "bootstrap": arguments.bootstrap,
                        "planned": releases,
                        "updated": updated,
                        "removed": removed,
                    },
                    indent=2,
                )
                + "\n",
                encoding="utf-8",
            )
        _print_result(arguments, releases, updated, removed)
        return 0
    except ValueError as error:
        print(f"RELEASE PREPARATION FAILED: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
