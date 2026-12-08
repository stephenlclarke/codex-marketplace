#!/usr/bin/env python3
"""Create a canonical skill skeleton inside its marketplace plugin."""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path

from skill_policy import (
    IDENTIFIER,
    MAXIMUM_CAPABILITY_LENGTH,
    MAXIMUM_CATEGORY_LENGTH,
    MAXIMUM_DEFAULT_PROMPT_LENGTH,
    MAXIMUM_DISPLAY_NAME_LENGTH,
    MAXIMUM_SHORT_DESCRIPTION_LENGTH,
    MINIMUM_SHORT_DESCRIPTION_LENGTH,
    validate_default_prompt_reference,
    validate_description,
    validate_presentation_text,
)


ROOT = Path(__file__).resolve().parents[1]
PLUGINS_ROOT = ROOT / "plugins"


def default_short_description(description: str) -> str:
    """Derive a readable scaffold value without splitting the final word."""
    normalised = " ".join(description.split())
    if len(normalised) <= MAXIMUM_SHORT_DESCRIPTION_LENGTH:
        return normalised
    shortened = normalised[:MAXIMUM_SHORT_DESCRIPTION_LENGTH]
    if " " in shortened:
        word_bounded = shortened.rsplit(" ", 1)[0].rstrip(" ,.;:")
        if len(word_bounded) >= MINIMUM_SHORT_DESCRIPTION_LENGTH:
            return word_bounded
    return shortened.rstrip()


def create_skill(
    identifier: str,
    description: str,
    *,
    display_name: str | None = None,
    short_description: str | None = None,
    category: str | None = None,
    capability: str | None = None,
    default_prompt: str | None = None,
) -> None:
    if not IDENTIFIER.fullmatch(identifier):
        raise ValueError("NAME must use lowercase kebab-case")
    description = description.strip()
    if not description:
        raise ValueError("DESCRIPTION must not be empty")
    validate_description(description, "DESCRIPTION")
    plugin_root = PLUGINS_ROOT / identifier
    skill_root = plugin_root / "skills" / identifier
    if plugin_root.exists():
        raise ValueError(f"plugins/{identifier} already exists")
    display_name = validate_presentation_text(
        display_name or identifier.replace("-", " ").title(),
        "DISPLAY_NAME",
        maximum=MAXIMUM_DISPLAY_NAME_LENGTH,
    )
    short_description = validate_presentation_text(
        short_description or default_short_description(description),
        "SHORT_DESCRIPTION",
        minimum=MINIMUM_SHORT_DESCRIPTION_LENGTH,
        maximum=MAXIMUM_SHORT_DESCRIPTION_LENGTH,
    )
    category = validate_presentation_text(
        category or "",
        "CATEGORY",
        maximum=MAXIMUM_CATEGORY_LENGTH,
    )
    capability = validate_presentation_text(
        capability or display_name,
        "CAPABILITY",
        maximum=MAXIMUM_CAPABILITY_LENGTH,
    )
    default_prompt = validate_presentation_text(
        default_prompt or f"Use ${identifier} when this skill matches the request.",
        "DEFAULT_PROMPT",
        maximum=MAXIMUM_DEFAULT_PROMPT_LENGTH,
    )
    validate_default_prompt_reference(default_prompt, identifier, "DEFAULT_PROMPT")

    skill_root.mkdir(parents=True)
    skill_file = skill_root / "SKILL.md"
    skill_file.write_text(
        "---\n"
        f"name: {identifier}\n"
        f"description: {json.dumps(description)}\n"
        "---\n\n"
        f"# {display_name}\n\n"
        "## Purpose\n\n"
        "Replace this sentence with the outcome the skill should produce.\n\n"
        "## Instructions\n\n"
        "Replace this list with the actions, checks and decisions Codex should follow.\n",
        encoding="utf-8",
    )
    agents_root = skill_root / "agents"
    agents_root.mkdir()
    (agents_root / "openai.yaml").write_text(
        "interface:\n"
        f"  display_name: {json.dumps(display_name)}\n"
        f"  short_description: {json.dumps(short_description)}\n"
        f"  default_prompt: {json.dumps(default_prompt)}\n",
        encoding="utf-8",
    )
    (skill_root / "publisher.yaml").write_text(
        f"category: {json.dumps(category)}\n"
        "capabilities:\n"
        f"  - {json.dumps(capability)}\n"
        '  - "Replace with another distinct user outcome"\n',
        encoding="utf-8",
    )
    relative_path = skill_file.relative_to(ROOT)
    print(f"Created plugins/{identifier}/skills/{identifier}/")
    print("\nNext steps:")
    print(f"  Complete {relative_path} and remove the scaffold text")
    print(f"  Review {relative_path.parent / 'agents/openai.yaml'}")
    print(f"  Review {relative_path.parent / 'publisher.yaml'}")
    print("  make check")
    print(f"  git add plugins/{identifier}/skills/{identifier}")
    print(f'  git commit -m "feat({identifier}): add {identifier} skill"')


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--name", default=os.environ.get("NEW_SKILL_NAME"))
    parser.add_argument(
        "--description",
        default=os.environ.get("NEW_SKILL_DESCRIPTION"),
        help="Say what the skill does and when Codex should use it",
    )
    parser.add_argument("--display-name", default=os.environ.get("NEW_SKILL_DISPLAY_NAME"))
    parser.add_argument(
        "--short-description",
        default=os.environ.get("NEW_SKILL_SHORT_DESCRIPTION"),
    )
    parser.add_argument(
        "--category",
        default=os.environ.get("NEW_SKILL_CATEGORY"),
        help="Choose a concise category that accurately describes the skill",
    )
    parser.add_argument("--capability", default=os.environ.get("NEW_SKILL_CAPABILITY"))
    parser.add_argument(
        "--default-prompt",
        default=os.environ.get("NEW_SKILL_DEFAULT_PROMPT"),
    )
    arguments = parser.parse_args()
    if not arguments.name or not arguments.description or not arguments.category:
        parser.error("--name, --description and --category are required")
    try:
        create_skill(
            arguments.name,
            arguments.description,
            display_name=arguments.display_name,
            short_description=arguments.short_description,
            category=arguments.category,
            capability=arguments.capability,
            default_prompt=arguments.default_prompt,
        )
        return 0
    except ValueError as error:
        print(f"NEW SKILL FAILED: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
