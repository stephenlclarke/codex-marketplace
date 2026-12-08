#!/usr/bin/env python3
"""Enforce Conventional Commits and skill-to-scope ownership in a Git range."""

from __future__ import annotations

import argparse
import sys

from conventional_commits import (
    ConventionalCommit,
    changed_skill_ids,
    changed_skill_ids_between,
    changes_generated_output,
    changes_generated_output_between,
    commit_message,
    commits_between,
    is_merge_commit,
    parse,
    skill_exists_at_commit,
    version_bump,
)
from skill_versions import latest_tagged_version

RANK = {"patch": 1, "minor": 2, "major": 3}


def _validate_release_intent(
    base: str, head: str, skill_id: str, conventional: ConventionalCommit
) -> list[str]:
    errors: list[str] = []
    title_intent = version_bump(conventional)
    commit_intents = []
    for commit_id in commits_between(base, head):
        commit = parse(commit_message(commit_id))
        if commit is not None and skill_id in changed_skill_ids(commit_id):
            intent = version_bump(commit)
            if intent is not None:
                commit_intents.append(intent)
    if title_intent is not None and commit_intents:
        highest_intent = max(commit_intents, key=RANK.__getitem__)
        if title_intent != highest_intent:
            errors.append(
                "pull request title release intent must match its highest skill commit: "
                f"title is {title_intent}, commits require {highest_intent}"
            )
    return errors


def validate_pull_request(
    base: str,
    head: str,
    title: str,
    allow_generated_bootstrap: bool,
) -> list[str]:
    errors: list[str] = []
    conventional = parse(title)
    if conventional is None:
        return [f"pull request title is not a Conventional Commit: {title!r}"]
    if changes_generated_output_between(base, head) and not allow_generated_bootstrap:
        errors.append(
            "pull request changes CI/CD-owned generated output; "
            "change plugins/<skill-id>/skills/<skill-id>/ instead"
        )
    skill_ids = changed_skill_ids_between(base, head)
    if len(skill_ids) > 1:
        errors.append(
            "pull request changes multiple skills; use one skill per pull request"
        )
        return errors
    if not skill_ids:
        return errors
    skill_id = next(iter(skill_ids))
    if conventional.scope != skill_id and not allow_generated_bootstrap:
        errors.append(
            f"pull request title must use scope ({skill_id}); "
            f"found ({conventional.scope or 'none'})"
        )
    if conventional.commit_type not in {"feat", "fix"}:
        errors.append(
            "pull request title for a skill change must use feat or fix; "
            f"found {conventional.commit_type}"
        )
    existed_at_base = skill_exists_at_commit(base, skill_id)
    exists_at_head = skill_exists_at_commit(head, skill_id)
    previously_released = latest_tagged_version(skill_id) is not None
    if (
        not existed_at_base
        and exists_at_head
        and not previously_released
        and conventional.commit_type != "feat"
    ):
        errors.append("pull request title for a new skill must use feat")
    if existed_at_base and not exists_at_head and not conventional.breaking:
        errors.append(
            "pull request title for a skill removal requires ! immediately before the colon"
        )
    errors.extend(_validate_release_intent(base, head, skill_id, conventional))
    return errors


def _validate_commit(commit_id: str, arguments: argparse.Namespace) -> list[str]:
    errors: list[str] = []
    message = commit_message(commit_id)
    conventional = parse(message)
    short_id = commit_id[:12]
    if conventional is None:
        errors.append(
            f"{short_id}: not a Conventional Commit: {message.splitlines()[0]!r}"
        )
        return errors
    generated_release_commit = (
        arguments.allow_generated_release_commits
        and conventional.commit_type == "chore"
        and conventional.scope == "release"
    )
    if (
        changes_generated_output(commit_id)
        and not arguments.allow_generated_bootstrap
        and not generated_release_commit
    ):
        errors.append(
            f"{short_id}: generated manifests and marketplace entries are CI/CD-owned; "
            "change plugins/<skill-id>/skills/<skill-id>/ instead"
        )
        return errors
    skill_ids = changed_skill_ids(commit_id)
    if len(skill_ids) > 1:
        errors.append(
            f"{short_id}: changes multiple skills; use one scoped commit per skill"
        )
        return errors
    if skill_ids:
        skill_id = next(iter(skill_ids))
        if conventional.scope != skill_id and not arguments.allow_generated_bootstrap:
            errors.append(
                f"{short_id}: skill changes must use scope ({skill_id}); "
                f"found ({conventional.scope or 'none'})"
            )
        if conventional.commit_type not in {"feat", "fix"}:
            errors.append(
                f"{short_id}: skill changes must use feat or fix; "
                f"found {conventional.commit_type}"
            )
        if (
            not skill_exists_at_commit(commit_id, skill_id)
            and not conventional.breaking
        ):
            errors.append(
                f"{short_id}: removing a skill requires ! or a BREAKING CHANGE footer"
            )
    return errors


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("base")
    parser.add_argument("head")
    parser.add_argument("--allow-generated-bootstrap", action="store_true")
    parser.add_argument("--allow-generated-release-commits", action="store_true")
    parser.add_argument("--pull-request-title")
    arguments = parser.parse_args()
    errors: list[str] = []

    if arguments.pull_request_title is not None:
        errors.extend(
            validate_pull_request(
                arguments.base,
                arguments.head,
                arguments.pull_request_title,
                arguments.allow_generated_bootstrap,
            )
        )

    for commit_id in commits_between(arguments.base, arguments.head):
        if is_merge_commit(commit_id):
            continue
        errors.extend(_validate_commit(commit_id, arguments))

    if errors:
        print("CONVENTIONAL COMMIT CHECK FAILED", file=sys.stderr)
        print("\n".join(errors), file=sys.stderr)
        return 1
    print("Conventional Commit check passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
