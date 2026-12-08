#!/usr/bin/env python3
"""Validate generated plugins against the native Codex plugin contract."""

from __future__ import annotations

import argparse
import re
import sys

from native_marketplace import (
    PLUGINS_ROOT,
    PORTABLE_PLUGIN_SCHEMA,
    discover_skills,
    load_json,
    load_skill_presentation,
    parse_frontmatter,
    plugin_short_description,
)

SEMVER = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")


def _portable_interface(identifier: str, portable_manifest: dict) -> dict:
    for field in ("$schema", "name", "version", "description", "author", "extensions"):
        if field not in portable_manifest:
            raise ValueError(
                f"{identifier} portable plugin manifest is missing {field}"
            )
    if portable_manifest["$schema"] != PORTABLE_PLUGIN_SCHEMA:
        raise ValueError(f"{identifier} portable plugin manifest has an invalid schema")
    if portable_manifest["name"] != identifier or not SEMVER.fullmatch(
        portable_manifest["version"]
    ):
        raise ValueError(
            f"{identifier} portable plugin manifest has an invalid name or version"
        )
    if (
        not isinstance(portable_manifest["description"], str)
        or not portable_manifest["description"].strip()
    ):
        raise ValueError(
            f"{identifier} portable plugin manifest requires a description"
        )
    if not isinstance(portable_manifest["author"], dict) or not portable_manifest[
        "author"
    ].get("name"):
        raise ValueError(f"{identifier} portable plugin manifest requires author.name")
    extensions = portable_manifest["extensions"]
    if not isinstance(extensions, dict) or not isinstance(
        extensions.get("com.openai"), dict
    ):
        raise ValueError(
            f"{identifier} portable plugin manifest requires extensions.com.openai"
        )
    portable_interface = extensions["com.openai"].get("interface")
    if not isinstance(portable_interface, dict):
        raise ValueError(
            f"{identifier} portable plugin manifest requires an OpenAI interface"
        )
    return portable_interface


def _validate_interface(identifier: str, interface: dict) -> None:
    for field in (
        "displayName",
        "shortDescription",
        "longDescription",
        "developerName",
        "category",
    ):
        if not isinstance(interface.get(field), str) or not interface[field].strip():
            raise ValueError(f"{identifier} plugin interface requires {field}")
    if not isinstance(interface.get("capabilities"), list) or not all(
        isinstance(value, str) and value.strip() for value in interface["capabilities"]
    ):
        raise ValueError(
            f"{identifier} plugin capabilities must be an array of strings"
        )
    prompts = interface.get("defaultPrompt")
    if (
        not isinstance(prompts, list)
        or not 1 <= len(prompts) <= 3
        or not all(
            isinstance(prompt, str) and prompt.strip() and len(prompt) <= 128
            for prompt in prompts
        )
    ):
        raise ValueError(
            f"{identifier} plugin defaultPrompt must contain one to three short strings"
        )


def _compatibility_interface(
    identifier: str, manifest: dict, portable_manifest: dict
) -> dict:
    for field in ("name", "version", "description", "author", "skills", "interface"):
        if field not in manifest:
            raise ValueError(
                f"{identifier} compatibility plugin manifest is missing {field}"
            )
    if manifest["name"] != identifier or not SEMVER.fullmatch(manifest["version"]):
        raise ValueError(
            f"{identifier} compatibility plugin manifest has an invalid name or version"
        )
    if any(
        manifest[field] != portable_manifest[field]
        for field in ("name", "version", "description")
    ):
        raise ValueError(f"{identifier} portable and compatibility manifests disagree")
    if not isinstance(manifest["author"], dict) or not manifest["author"].get("name"):
        raise ValueError(
            f"{identifier} compatibility plugin manifest requires author.name"
        )
    if manifest["skills"] != "./skills/":
        raise ValueError(
            f"{identifier} compatibility plugin manifest has an invalid skills path"
        )
    interface = manifest["interface"]
    if not isinstance(interface, dict):
        raise ValueError(f"{identifier} plugin interface must be an object")
    _validate_interface(identifier, interface)
    return interface


def validate_plugin(identifier: str, allow_pending: bool) -> bool:
    root = PLUGINS_ROOT / identifier
    portable_manifest_path = root / "plugin.json"
    compatibility_manifest_path = root / ".codex-plugin/plugin.json"
    skill_path = root / "skills" / identifier / "SKILL.md"
    if (
        not portable_manifest_path.is_file()
        or not compatibility_manifest_path.is_file()
        or not skill_path.is_file()
    ):
        if allow_pending:
            return False
        raise ValueError(f"{identifier} is missing generated native plugin files")
    portable_manifest = load_json(portable_manifest_path)
    portable_interface = _portable_interface(identifier, portable_manifest)
    manifest = load_json(compatibility_manifest_path)
    interface = _compatibility_interface(identifier, manifest, portable_manifest)
    metadata = parse_frontmatter(skill_path)
    if metadata.get("name") != identifier or not isinstance(
        metadata.get("description"), str
    ):
        raise ValueError(f"{identifier} generated skill frontmatter is invalid")
    display_name, short_description, default_prompt, category, capabilities = (
        load_skill_presentation(skill_path.parent)
    )
    expected_interface = {
        "displayName": display_name,
        "shortDescription": plugin_short_description(short_description),
        "longDescription": metadata["description"],
        "developerName": "Stephen Clarke",
        "category": category,
        "capabilities": list(capabilities),
        "defaultPrompt": [default_prompt],
    }
    if interface != expected_interface or portable_interface != expected_interface:
        if allow_pending:
            return False
        raise ValueError(f"{identifier} generated plugin presentation is stale")
    return True


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--allow-pending-publish", action="store_true")
    arguments = parser.parse_args()
    try:
        validated = sum(
            validate_plugin(identifier, arguments.allow_pending_publish)
            for identifier in discover_skills()
        )
        print(f"Validated native plugin contract: {validated} plugin(s)")
        return 0
    except (OSError, ValueError) as error:
        print(f"NATIVE PLUGIN VALIDATION FAILED: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
