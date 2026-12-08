#!/usr/bin/env python3
"""Validate canonical skill source and CI/CD-generated marketplace metadata."""

from __future__ import annotations

import argparse
import re
import sys
from native_marketplace import (
    DEPRECATIONS_PATH,
    MARKETPLACE_PATH,
    PLUGINS_ROOT,
    PORTABLE_PLUGIN_SCHEMA,
    ROOT,
    discover_skills,
    load_json,
    plugin_version,
    plugin_short_description,
)
from skill_policy import IDENTIFIER
from skill_payloads import validate_skill_payloads

SEMVER = re.compile(r"^\d+\.\d+\.\d+$")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--allow-pending-publish", action="store_true")
    arguments = parser.parse_args()
    try:
        skills = discover_skills()
        checked_payloads = validate_skill_payloads(
            (skill.path for skill in skills.values()),
            ROOT,
        )
        marketplace = load_json(MARKETPLACE_PATH) if MARKETPLACE_PATH.is_file() else {"plugins": []}
        entries = {entry.get("name"): entry for entry in marketplace.get("plugins", [])}
        if len(entries) != len(marketplace.get("plugins", [])):
            raise ValueError("marketplace contains duplicate plugin entries")
        pending = 0
        for identifier, skill in skills.items():
            plugin_root = PLUGINS_ROOT / identifier
            portable_manifest_path = plugin_root / "plugin.json"
            compatibility_manifest_path = plugin_root / ".codex-plugin/plugin.json"
            skill_file = skill.path / "SKILL.md"
            entry = entries.get(identifier)
            if (
                not portable_manifest_path.is_file()
                or not compatibility_manifest_path.is_file()
                or not skill_file.is_file()
                or entry is None
            ):
                if arguments.allow_pending_publish:
                    pending += 1
                    continue
                raise ValueError(f"missing CI/CD-generated plugin for {identifier}")
            portable_manifest = load_json(portable_manifest_path)
            compatibility_manifest = load_json(compatibility_manifest_path)
            if (
                portable_manifest.get("$schema") != PORTABLE_PLUGIN_SCHEMA
                or portable_manifest.get("name") != identifier
                or not SEMVER.fullmatch(plugin_version(identifier) or "")
            ):
                raise ValueError(f"invalid generated plugin manifest for {identifier}")
            if any(
                compatibility_manifest.get(field) != portable_manifest.get(field)
                for field in ("name", "version", "description")
            ):
                raise ValueError(f"generated plugin manifests disagree for {identifier}")
            if portable_manifest.get("description") != skill.description:
                if arguments.allow_pending_publish:
                    pending += 1
                    continue
                raise ValueError(f"generated plugin description is stale for {identifier}")
            if compatibility_manifest.get("skills") != "./skills/":
                raise ValueError(f"generated plugin skills path is invalid for {identifier}")
            if entry.get("source") != {"source": "local", "path": f"./plugins/{identifier}"}:
                raise ValueError(f"marketplace source is invalid for {identifier}")
            expected_interface = {
                "displayName": skill.display_name,
                "shortDescription": plugin_short_description(skill.short_description),
                "longDescription": skill.description,
                "developerName": "Stephen Clarke",
                "category": skill.category,
                "capabilities": list(skill.capabilities),
                "defaultPrompt": [skill.default_prompt],
            }
            if (
                compatibility_manifest.get("interface") != expected_interface
                or entry.get("category") != skill.category
            ):
                if arguments.allow_pending_publish:
                    pending += 1
                    continue
                raise ValueError(f"generated plugin presentation is stale for {identifier}")
        unknown_entries = sorted(set(entries) - set(skills))
        if unknown_entries:
            if arguments.allow_pending_publish:
                pending += len(unknown_entries)
            else:
                raise ValueError(
                    "marketplace contains entries without canonical skills: "
                    + ", ".join(unknown_entries)
                )
        if DEPRECATIONS_PATH.is_file():
            deprecations = load_json(DEPRECATIONS_PATH)
            if deprecations.get("marketplace") != "codex-marketplace":
                raise ValueError("retirement record has the wrong marketplace")
            retired_plugins = deprecations.get("plugins")
            if not isinstance(retired_plugins, list):
                raise ValueError("retirement record is missing plugins")
            retired: set[str] = set()
            for record in retired_plugins:
                if not isinstance(record, dict) or set(record) != {
                    "name",
                    "lastVersion",
                    "lastTag",
                }:
                    raise ValueError("retirement record contains an invalid plugin")
                identifier = record.get("name")
                version = record.get("lastVersion")
                if (
                    not isinstance(identifier, str)
                    or IDENTIFIER.fullmatch(identifier) is None
                    or not isinstance(version, str)
                    or SEMVER.fullmatch(version) is None
                    or record.get("lastTag") != f"skill/{identifier}/v{version}"
                ):
                    raise ValueError("retirement record contains invalid release details")
                if identifier in retired:
                    raise ValueError("retirement record contains duplicate plugins")
                if identifier in skills or identifier in entries:
                    raise ValueError(f"active plugin is marked as retired: {identifier}")
                retired.add(identifier)
        elif not arguments.allow_pending_publish:
            raise ValueError("missing CI/CD-generated retirement record")
        summary = f"Validated native marketplace: {len(skills)} skill(s)"
        if checked_payloads:
            summary += f"; {checked_payloads} bundled script(s) syntax-checked"
        if pending:
            summary += f"; {pending} pending"
        print(summary)
        return 0
    except ValueError as error:
        print(f"VALIDATION FAILED: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
