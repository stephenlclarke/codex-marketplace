#!/usr/bin/env python3
"""Shared, dependency-free policy checks for marketplace skill source."""

from __future__ import annotations

import re
from pathlib import Path


IDENTIFIER = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*$")
MINIMUM_DESCRIPTION_LENGTH = 40
MINIMUM_INSTRUCTION_LENGTH = 80
MAXIMUM_DISPLAY_NAME_LENGTH = 80
MINIMUM_SHORT_DESCRIPTION_LENGTH = 25
MAXIMUM_SHORT_DESCRIPTION_LENGTH = 64
MAXIMUM_DEFAULT_PROMPT_LENGTH = 128
MAXIMUM_CATEGORY_LENGTH = 80
MAXIMUM_CAPABILITY_LENGTH = 120
MAXIMUM_SKILL_FILES = 100
MAXIMUM_FILE_BYTES = 1024 * 1024
MAXIMUM_SKILL_BYTES = 5 * 1024 * 1024
RESERVED_SKILL_PATH_NAMES = {
    ".coverage",
    ".git",
    ".pytest_cache",
    ".venv",
    "__pycache__",
    "node_modules",
}
SCAFFOLD_MARKERS = (
    "Replace this sentence with the outcome the skill should produce.",
    "Replace this list with the actions, checks and decisions Codex should follow.",
)


def validate_presentation_text(
    value: str,
    label: str,
    *,
    minimum: int = 1,
    maximum: int,
) -> str:
    """Apply the shared length and single-line rules for marketplace metadata."""
    text = value.strip()
    if not text:
        raise ValueError(f"{label} must not be empty")
    if "\n" in text or "\r" in text:
        raise ValueError(f"{label} must be one line")
    if not minimum <= len(text) <= maximum:
        raise ValueError(f"{label} must be {minimum} to {maximum} characters")
    return text


def validate_default_prompt_reference(value: str, identifier: str, label: str) -> None:
    """Require a complete skill token rather than a matching identifier prefix."""
    reference = re.compile(rf"\${re.escape(identifier)}(?![A-Za-z0-9_-])")
    if reference.search(value) is None:
        raise ValueError(f"{label} must contain ${identifier}")


def validate_skill_tree(skill_root: Path, display_root: Path) -> None:
    """Reject unsafe or unexpectedly large files before packaging a skill."""
    relative_root = skill_root.relative_to(display_root)
    if skill_root.is_symlink():
        raise ValueError(f"{relative_root} must not be a symbolic link")

    file_count = 0
    total_bytes = 0
    for path in skill_root.rglob("*"):
        relative_path = path.relative_to(display_root)
        skill_relative_path = path.relative_to(skill_root)
        reserved_name = next(
            (part for part in skill_relative_path.parts if part in RESERVED_SKILL_PATH_NAMES),
            None,
        )
        if reserved_name is not None:
            raise ValueError(
                f"{relative_path} uses reserved path name {reserved_name}; "
                "development dependencies, caches and repository metadata must not be packaged"
            )
        if path.is_symlink():
            raise ValueError(f"{relative_path} must not be a symbolic link")
        if path.is_dir():
            continue
        if not path.is_file():
            raise ValueError(f"{relative_path} must be a regular file")

        file_count += 1
        size = path.stat().st_size
        total_bytes += size
        if size > MAXIMUM_FILE_BYTES:
            raise ValueError(
                f"{relative_path} exceeds the {MAXIMUM_FILE_BYTES // (1024 * 1024)} MiB file limit"
            )

    if file_count > MAXIMUM_SKILL_FILES:
        raise ValueError(f"{relative_root} exceeds the {MAXIMUM_SKILL_FILES}-file limit")
    if total_bytes > MAXIMUM_SKILL_BYTES:
        raise ValueError(
            f"{relative_root} exceeds the {MAXIMUM_SKILL_BYTES // (1024 * 1024)} MiB total limit"
        )


def validate_description(description: str, label: str) -> None:
    """Require enough discovery detail to describe both purpose and activation."""
    if len(description.strip()) < MINIMUM_DESCRIPTION_LENGTH:
        raise ValueError(
            f"{label} must be at least {MINIMUM_DESCRIPTION_LENGTH} characters "
            "and say what the skill does and when to use it"
        )


def validate_skill_quality(skill_file: Path, description: str, display_root: Path) -> None:
    """Catch incomplete scaffolds and skills without usable instructions."""
    relative_path = skill_file.relative_to(display_root)
    validate_description(description, f"{relative_path} description")

    contents = skill_file.read_text(encoding="utf-8")
    marker = next((value for value in SCAFFOLD_MARKERS if value in contents), None)
    if marker is not None:
        raise ValueError(f"{relative_path} still contains scaffold text: {marker}")

    lines = contents.splitlines()
    try:
        frontmatter_end = lines.index("---", 1)
    except ValueError as error:
        raise ValueError(f"{relative_path} frontmatter is not closed") from error
    instruction_lines = [
        line.strip()
        for line in lines[frontmatter_end + 1 :]
        if line.strip() and not line.lstrip().startswith("#")
    ]
    instruction_text = " ".join(instruction_lines)
    if len(instruction_text) < MINIMUM_INSTRUCTION_LENGTH:
        raise ValueError(
            f"{relative_path} must contain substantive workflow instructions "
            f"after its frontmatter (at least {MINIMUM_INSTRUCTION_LENGTH} characters)"
        )
