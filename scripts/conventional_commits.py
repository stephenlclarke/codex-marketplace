#!/usr/bin/env python3
"""Parse Conventional Commit messages and inspect their changed skill paths."""

from __future__ import annotations

from dataclasses import dataclass
import re
import subprocess


HEADER = re.compile(
    r"^(?P<type>[a-z]+)(?:\((?P<scope>[^()\r\n]+)\))?(?P<breaking>!)?: (?P<description>.+)$"
)
SKILL_PATH = re.compile(r"^plugins/([^/]+)/skills/([^/]+)/")
GENERATED_MANIFEST_PATH = re.compile(
    r"^plugins/([^/]+)/(?:plugin\.json|\.codex-plugin/plugin\.json)$"
)
GENERATED_INDEX_PATHS = {
    ".agents/plugins/marketplace.json",
    ".agents/plugins/deprecations.json",
}


@dataclass(frozen=True)
class ConventionalCommit:
    commit_type: str
    scope: str | None
    description: str
    breaking: bool


def run_git(*arguments: str) -> str:
    return subprocess.run(
        ["git", *arguments],
        capture_output=True,
        check=True,
        text=True,
    ).stdout


def parse(message: str) -> ConventionalCommit | None:
    lines = message.strip().splitlines()
    if not lines:
        return None
    match = HEADER.fullmatch(lines[0])
    if match is None:
        return None
    breaking = bool(match.group("breaking")) or any(
        line.startswith(("BREAKING CHANGE:", "BREAKING-CHANGE:")) for line in lines[1:]
    )
    return ConventionalCommit(
        commit_type=match.group("type"),
        scope=match.group("scope"),
        description=match.group("description"),
        breaking=breaking,
    )


def commits_between(base: str, head: str) -> list[str]:
    return run_git("rev-list", "--reverse", f"{base}..{head}").splitlines()


def commit_message(commit: str) -> str:
    return run_git("log", "-1", "--format=%B", commit)


def is_merge_commit(commit: str) -> bool:
    return len(run_git("rev-list", "--parents", "-n", "1", commit).split()) > 2


def changed_skill_ids(commit: str) -> set[str]:
    changed_paths = changed_paths_for(commit)
    return {
        match.group(1)
        for path in changed_paths
        if (match := SKILL_PATH.match(path)) is not None and match.group(1) == match.group(2)
    }


def changed_paths_for(commit: str) -> list[str]:
    """Read literal commit paths, counting both sides of each rename."""
    changed_paths = run_git(
        "diff-tree", "--no-commit-id", "--no-renames", "--name-only", "-z", "-r", commit,
    )
    return [path for path in changed_paths.split("\0") if path]


def changed_paths_between(base: str, head: str) -> list[str]:
    """Read literal PR paths, counting both sides of each rename."""
    changed_paths = run_git(
        "diff", "--no-renames", "--name-only", "-z", base, head, "--",
    )
    return [path for path in changed_paths.split("\0") if path]


def changed_skill_ids_between(base: str, head: str) -> set[str]:
    return {
        match.group(1)
        for path in changed_paths_between(base, head)
        if (match := SKILL_PATH.match(path)) is not None and match.group(1) == match.group(2)
    }


def changes_generated_output(commit: str) -> bool:
    changes = run_git(
        "diff-tree", "--no-commit-id", "--no-renames", "--name-status", "-z", "-r", commit
    )
    return _has_disallowed_generated_change(changes, commit)


def changes_generated_output_between(base: str, head: str) -> bool:
    changes = run_git("diff", "--no-renames", "--name-status", "-z", base, head, "--")
    return _has_disallowed_generated_change(changes, head)


def _has_disallowed_generated_change(changes: str, revision: str) -> bool:
    """Inspect literal paths; renames are reported as separate delete/add pairs."""
    fields = changes.split("\0")
    for status, path in zip(fields[::2], fields[1::2]):
        if path in GENERATED_INDEX_PATHS:
            return True
        match = GENERATED_MANIFEST_PATH.fullmatch(path)
        if match is None:
            continue
        identifier = match.group(1)
        if status == "D" and not skill_exists_at_commit(revision, identifier):
            continue
        return True
    return False


def skill_exists_at_commit(commit: str, identifier: str) -> bool:
    result = subprocess.run(
        [
            "git",
            "cat-file",
            "-e",
            f"{commit}:plugins/{identifier}/skills/{identifier}/SKILL.md",
        ],
        capture_output=True,
        text=True,
    )
    return result.returncode == 0


def version_bump(commit: ConventionalCommit) -> str | None:
    if commit.breaking:
        return "major"
    if commit.commit_type == "feat":
        return "minor"
    if commit.commit_type == "fix":
        return "patch"
    return None
