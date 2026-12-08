#!/usr/bin/env python3
"""Generate plugin manifests and marketplace entries from canonical skill source."""

from __future__ import annotations

import json
from collections.abc import Hashable
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import yaml
from skill_policy import (
    IDENTIFIER,
    MAXIMUM_CAPABILITY_LENGTH,
    MAXIMUM_CATEGORY_LENGTH,
    MAXIMUM_DEFAULT_PROMPT_LENGTH,
    MAXIMUM_DISPLAY_NAME_LENGTH,
    MAXIMUM_SHORT_DESCRIPTION_LENGTH,
    MINIMUM_SHORT_DESCRIPTION_LENGTH,
    validate_default_prompt_reference,
    validate_presentation_text,
    validate_skill_quality,
    validate_skill_tree,
)

ROOT = Path(__file__).resolve().parents[1]
PLUGINS_ROOT = ROOT / "plugins"
MARKETPLACE_PATH = ROOT / ".agents/plugins/marketplace.json"
DEPRECATIONS_PATH = ROOT / ".agents/plugins/deprecations.json"
PLUGIN_MANIFEST = "plugin.json"
DEVELOPER_NAME = "Stephen Clarke"
PORTABLE_PLUGIN_SCHEMA = "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json"


class UniqueKeyLoader(yaml.SafeLoader):
    """Safe YAML loader that rejects duplicate mapping keys."""


def _construct_unique_mapping(
    loader: UniqueKeyLoader,
    node: yaml.nodes.MappingNode,
    deep: bool = False,
) -> dict[Any, Any]:
    mapping: dict[Any, Any] = {}
    for key_node, value_node in node.value:
        key = loader.construct_object(key_node, deep=deep)
        if not isinstance(key, Hashable):
            raise ValueError("YAML mapping keys must be scalar values")
        if key in mapping:
            raise ValueError(f"duplicate YAML field: {key}")
        mapping[key] = loader.construct_object(value_node, deep=deep)
    return mapping


UniqueKeyLoader.add_constructor(
    yaml.resolver.BaseResolver.DEFAULT_MAPPING_TAG,
    _construct_unique_mapping,
)


def _reject_duplicate_json_fields(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    value: dict[str, Any] = {}
    for key, item in pairs:
        if key in value:
            raise ValueError(f"duplicate JSON field: {key}")
        value[key] = item
    return value


@dataclass(frozen=True)
class Skill:
    identifier: str
    description: str
    display_name: str
    short_description: str
    default_prompt: str
    category: str
    capabilities: tuple[str, ...]
    path: Path


def _display_path(path: Path) -> Path:
    try:
        return path.relative_to(ROOT)
    except ValueError:
        return path


def load_yaml(path: Path) -> dict[str, object]:
    try:
        value = yaml.load(path.read_text(encoding="utf-8"), Loader=UniqueKeyLoader)
    except (OSError, ValueError, yaml.YAMLError) as error:
        raise ValueError(
            f"{_display_path(path)} contains invalid YAML: {error}"
        ) from error
    if not isinstance(value, dict):
        raise ValueError(f"{_display_path(path)} must contain a YAML object")
    return value


def _required_text(value: object, path: Path, field: str) -> str:
    if not isinstance(value, str) or not value.strip():
        raise ValueError(f"{_display_path(path)} requires {field}")
    return value.strip()


def _single_line_text(
    value: object,
    path: Path,
    field: str,
    *,
    minimum: int = 1,
    maximum: int,
) -> str:
    text = _required_text(value, path, field)
    return validate_presentation_text(
        text,
        f"{_display_path(path)} {field}",
        minimum=minimum,
        maximum=maximum,
    )


def load_skill_presentation(
    skill_root: Path,
) -> tuple[str, str, str, str, tuple[str, ...]]:
    """Load contributor-owned discovery and marketplace presentation metadata."""
    interface_path = skill_root / "agents/openai.yaml"
    publisher_path = skill_root / "publisher.yaml"
    for path in (interface_path, publisher_path):
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"{_display_path(path)} must be a real file")

    agent_metadata = load_yaml(interface_path)
    interface = agent_metadata.get("interface")
    if not isinstance(interface, dict):
        raise ValueError(f"{_display_path(interface_path)} requires interface")
    display_name = _single_line_text(
        interface.get("display_name"),
        interface_path,
        "interface.display_name",
        maximum=MAXIMUM_DISPLAY_NAME_LENGTH,
    )
    short_description = _single_line_text(
        interface.get("short_description"),
        interface_path,
        "interface.short_description",
        minimum=MINIMUM_SHORT_DESCRIPTION_LENGTH,
        maximum=MAXIMUM_SHORT_DESCRIPTION_LENGTH,
    )
    default_prompt = _single_line_text(
        interface.get("default_prompt"),
        interface_path,
        "interface.default_prompt",
        maximum=MAXIMUM_DEFAULT_PROMPT_LENGTH,
    )
    validate_default_prompt_reference(
        default_prompt,
        skill_root.name,
        f"{_display_path(interface_path)} interface.default_prompt",
    )

    publisher = load_yaml(publisher_path)
    category = _single_line_text(
        publisher.get("category"),
        publisher_path,
        "category",
        maximum=MAXIMUM_CATEGORY_LENGTH,
    )
    raw_capabilities = publisher.get("capabilities")
    if not isinstance(raw_capabilities, list) or not 2 <= len(raw_capabilities) <= 5:
        raise ValueError(
            f"{_display_path(publisher_path)} capabilities must contain 2 to 5 entries"
        )
    capabilities = tuple(
        _single_line_text(
            value,
            publisher_path,
            "capabilities entries",
            maximum=MAXIMUM_CAPABILITY_LENGTH,
        )
        for value in raw_capabilities
    )
    if any(value.startswith("Replace with ") for value in capabilities):
        raise ValueError(
            f"{_display_path(publisher_path)} capabilities contain scaffold text"
        )
    if len(set(capabilities)) != len(capabilities):
        raise ValueError(f"{_display_path(publisher_path)} capabilities must be unique")
    return display_name, short_description, default_prompt, category, capabilities


def parse_frontmatter(path: Path) -> dict[str, object]:
    lines = path.read_text(encoding="utf-8").splitlines()
    if not lines or lines[0] != "---":
        raise ValueError(f"{path.relative_to(ROOT)} must begin with YAML frontmatter")
    try:
        end = lines.index("---", 1)
    except ValueError as error:
        raise ValueError(
            f"{path.relative_to(ROOT)} frontmatter is not closed"
        ) from error
    try:
        metadata = yaml.load("\n".join(lines[1:end]), Loader=UniqueKeyLoader)
    except (ValueError, yaml.YAMLError) as error:
        raise ValueError(
            f"{path.relative_to(ROOT)} frontmatter is invalid YAML: {error}"
        ) from error
    if not isinstance(metadata, dict):
        raise ValueError(f"{path.relative_to(ROOT)} frontmatter must be a YAML object")
    return metadata


def validate_catalogue_paths() -> None:
    """Reject redirected catalogue paths before source reads or generation writes."""
    for relative in (".agents", ".agents/plugins"):
        path = ROOT / relative
        if path.is_symlink() or (path.exists() and not path.is_dir()):
            raise ValueError(f"{relative} must be a real directory")
    for relative in (
        ".agents/plugins/marketplace.json",
        ".agents/plugins/deprecations.json",
    ):
        path = ROOT / relative
        if path.is_symlink() or (path.exists() and not path.is_file()):
            raise ValueError(f"{relative} must be a real file")


def _validate_compatibility_root(plugin_root: Path) -> None:
    compatibility_root = plugin_root / ".codex-plugin"
    if compatibility_root.exists() or compatibility_root.is_symlink():
        compatibility_manifest = compatibility_root / PLUGIN_MANIFEST
        if compatibility_root.is_symlink() or not compatibility_root.is_dir():
            raise ValueError(
                f"{compatibility_root.relative_to(ROOT)} must be a real directory"
            )
        if sorted(compatibility_root.iterdir()) != [compatibility_manifest]:
            raise ValueError(
                f"{compatibility_root.relative_to(ROOT)} must contain only plugin.json"
            )
        if compatibility_manifest.is_symlink() or not compatibility_manifest.is_file():
            raise ValueError(
                f"{compatibility_manifest.relative_to(ROOT)} must be a real file"
            )


def _validate_plugin_root(plugin_root: Path) -> None:
    if plugin_root.is_symlink() or not plugin_root.is_dir():
        raise ValueError(f"{plugin_root.relative_to(ROOT)} must be a plugin directory")
    identifier = plugin_root.name
    if not IDENTIFIER.fullmatch(identifier):
        raise ValueError(
            f"{plugin_root.relative_to(ROOT)} name must use lowercase kebab-case"
        )
    allowed_entries = {".codex-plugin", PLUGIN_MANIFEST, "skills"}
    unexpected_entries = sorted(
        entry.name
        for entry in plugin_root.iterdir()
        if entry.name not in allowed_entries
    )
    if unexpected_entries:
        raise ValueError(
            f"{plugin_root.relative_to(ROOT)} contains unsupported plugin-root entries: "
            + ", ".join(unexpected_entries)
        )
    portable_manifest = plugin_root / PLUGIN_MANIFEST
    if (portable_manifest.exists() or portable_manifest.is_symlink()) and (
        portable_manifest.is_symlink() or not portable_manifest.is_file()
    ):
        raise ValueError(f"{portable_manifest.relative_to(ROOT)} must be a real file")
    _validate_compatibility_root(plugin_root)


def _load_skill(plugin_root: Path) -> Skill:
    identifier = plugin_root.name
    skills_root = plugin_root / "skills"
    path = skills_root / identifier
    skill_file = path / "SKILL.md"
    if skills_root.is_symlink() or not skills_root.is_dir():
        raise ValueError(f"{skills_root.relative_to(ROOT)} must be a skills directory")
    skill_entries = sorted(skills_root.iterdir())
    if skill_entries != [path]:
        raise ValueError(
            f"{skills_root.relative_to(ROOT)} must contain only the {identifier} skill"
        )
    if path.is_symlink() or not path.is_dir():
        raise ValueError(f"{path.relative_to(ROOT)} must be a skill directory")
    if not skill_file.is_file():
        raise ValueError(f"{path.relative_to(ROOT)} must contain SKILL.md")
    validate_skill_tree(path, ROOT)
    metadata = parse_frontmatter(skill_file)
    metadata_identifier = metadata.get("name")
    description = metadata.get("description")
    if not isinstance(metadata_identifier, str):
        raise ValueError(f"{skill_file.relative_to(ROOT)} name must be a string")
    if not isinstance(description, str):
        raise ValueError(f"{skill_file.relative_to(ROOT)} description must be a string")
    if metadata_identifier != identifier:
        raise ValueError(
            f"{skill_file.relative_to(ROOT)} name must match directory {path.name}"
        )
    validate_skill_quality(skill_file, description, ROOT)
    display_name, short_description, default_prompt, category, capabilities = (
        load_skill_presentation(path)
    )
    return Skill(
        identifier,
        description,
        display_name,
        short_description,
        default_prompt,
        category,
        capabilities,
        path,
    )


def discover_skills() -> dict[str, Skill]:
    validate_catalogue_paths()
    discovered: dict[str, Skill] = {}
    if PLUGINS_ROOT.is_symlink() or (
        PLUGINS_ROOT.exists() and not PLUGINS_ROOT.is_dir()
    ):
        raise ValueError("plugins must be a real directory")
    for plugin_root in sorted(PLUGINS_ROOT.iterdir() if PLUGINS_ROOT.exists() else []):
        _validate_plugin_root(plugin_root)
        discovered[plugin_root.name] = _load_skill(plugin_root)
    return discovered


def load_json(path: Path) -> dict:
    try:
        value = json.loads(
            path.read_text(encoding="utf-8"),
            object_pairs_hook=_reject_duplicate_json_fields,
        )
    except ValueError as error:
        raise ValueError(f"{path} contains invalid JSON: {error}") from error
    if not isinstance(value, dict):
        raise ValueError(f"{path} must contain a JSON object")
    return value


def write_json(path: Path, value: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")


def plugin_version(identifier: str) -> str | None:
    plugin_root = PLUGINS_ROOT / identifier
    portable_manifest = plugin_root / PLUGIN_MANIFEST
    compatibility_manifest = plugin_root / ".codex-plugin/plugin.json"
    if portable_manifest.is_file():
        return load_json(portable_manifest).get("version")
    if compatibility_manifest.is_file():
        return load_json(compatibility_manifest).get("version")
    return None


def plugin_short_description(value: str) -> str:
    """Fit skill UI copy into the plugin listing's 30-character subtitle."""
    if len(value) <= 30:
        return value
    prefix = value[:30]
    if value[30] == " ":
        return prefix
    return prefix.rsplit(" ", 1)[0] if " " in prefix else prefix


def generate_plugins(
    versions: dict[str, str],
    deprecated_versions: dict[str, str] | None = None,
) -> None:
    skills = discover_skills()
    if set(versions) != set(skills):
        raise ValueError("every canonical skill requires exactly one generated version")
    entries: list[dict] = []
    for identifier, skill in skills.items():
        version = versions[identifier]
        plugin_root = PLUGINS_ROOT / identifier
        interface = {
            "displayName": skill.display_name,
            "shortDescription": plugin_short_description(skill.short_description),
            "longDescription": skill.description,
            "developerName": DEVELOPER_NAME,
            "category": skill.category,
            "capabilities": list(skill.capabilities),
            "defaultPrompt": [skill.default_prompt],
        }
        write_json(
            plugin_root / PLUGIN_MANIFEST,
            {
                "$schema": PORTABLE_PLUGIN_SCHEMA,
                "name": identifier,
                "version": version,
                "description": skill.description,
                "author": {"name": DEVELOPER_NAME},
                "extensions": {"com.openai": {"interface": interface}},
            },
        )
        write_json(
            plugin_root / ".codex-plugin/plugin.json",
            {
                "name": identifier,
                "version": version,
                "description": skill.description,
                "author": {"name": DEVELOPER_NAME},
                "skills": "./skills/",
                "interface": interface,
            },
        )
        entries.append(
            {
                "name": identifier,
                "source": {"source": "local", "path": f"./plugins/{identifier}"},
                "policy": {"installation": "AVAILABLE", "authentication": "ON_INSTALL"},
                "category": skill.category,
            }
        )
    write_json(
        MARKETPLACE_PATH,
        {
            "name": "codex-marketplace",
            "interface": {"displayName": "Community Skills"},
            "plugins": entries,
        },
    )
    deprecated_versions = deprecated_versions or {}
    overlap = set(deprecated_versions) & set(skills)
    if overlap:
        raise ValueError(
            "active skills cannot be marked as retired: " + ", ".join(sorted(overlap))
        )
    write_json(
        DEPRECATIONS_PATH,
        {
            "marketplace": "codex-marketplace",
            "plugins": [
                {
                    "name": identifier,
                    "lastVersion": version,
                    "lastTag": f"skill/{identifier}/v{version}",
                }
                for identifier, version in sorted(deprecated_versions.items())
            ],
        },
    )
