#!/usr/bin/env python3
"""Find and create protected marketplace release markers."""

from __future__ import annotations

import argparse
import subprocess
import sys


MARKER_PREFIX = "marketplace-release/"


def git(*arguments: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(["git", *arguments], capture_output=True, text=True, check=False)


def latest_marker(ref: str = "HEAD") -> str | None:
    """Return the newest marked release commit on the first-parent history."""
    history = git("rev-list", "--first-parent", ref)
    if history.returncode:
        raise ValueError(history.stderr.strip())
    for commit in history.stdout.splitlines():
        tags = git("tag", "--points-at", commit, "--list", f"{MARKER_PREFIX}*")
        if tags.returncode:
            raise ValueError(tags.stderr.strip())
        if tags.stdout.strip():
            return commit
    return None


def latest_source(ref: str = "HEAD") -> str | None:
    """Return the source commit recorded by the newest release marker."""
    release_commit = latest_marker(ref)
    if release_commit is None:
        return None
    tags = git("tag", "--points-at", release_commit, "--list", f"{MARKER_PREFIX}*")
    if tags.returncode:
        raise ValueError(tags.stderr.strip())
    markers = sorted(tag for tag in tags.stdout.splitlines() if tag.startswith(MARKER_PREFIX))
    if len(markers) != 1:
        raise ValueError(f"release commit {release_commit} must have exactly one release marker")
    source_commit = markers[0][len(MARKER_PREFIX) :]
    source = git("rev-parse", "--verify", f"{source_commit}^{{commit}}")
    if source.returncode:
        raise ValueError(f"release marker records invalid source commit {source_commit}")
    return source.stdout.strip()


def create_marker(source_commit: str) -> str:
    """Tag HEAD as the release that processed one source commit."""
    source = git("rev-parse", "--verify", f"{source_commit}^{{commit}}")
    if source.returncode:
        raise ValueError(f"invalid source commit {source_commit}: {source.stderr.strip()}")
    tag = f"{MARKER_PREFIX}{source.stdout.strip()}"
    existing = git("rev-parse", "-q", "--verify", f"refs/tags/{tag}")
    if existing.returncode == 0:
        target = git("rev-list", "-n", "1", tag)
        head = git("rev-parse", "HEAD")
        if target.stdout.strip() != head.stdout.strip():
            raise ValueError(f"existing release marker points elsewhere: {tag}")
        return tag
    result = git(
        "-c",
        "tag.gpgSign=false",
        "tag",
        "-a",
        tag,
        "-m",
        f"Marketplace release for source {source.stdout.strip()}",
    )
    if result.returncode:
        raise ValueError(result.stderr.strip())
    return tag


def main() -> int:
    parser = argparse.ArgumentParser()
    subparsers = parser.add_subparsers(dest="command", required=True)
    find = subparsers.add_parser("find")
    find.add_argument("--ref", default="HEAD")
    find_source = subparsers.add_parser("find-source")
    find_source.add_argument("--ref", default="HEAD")
    create = subparsers.add_parser("create")
    create.add_argument("source_commit")
    arguments = parser.parse_args()
    try:
        if arguments.command == "find":
            marker = latest_marker(arguments.ref)
            if marker is not None:
                print(marker)
        elif arguments.command == "find-source":
            source = latest_source(arguments.ref)
            if source is not None:
                print(source)
        else:
            print(create_marker(arguments.source_commit))
        return 0
    except ValueError as error:
        print(f"RELEASE MARKER FAILED: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
