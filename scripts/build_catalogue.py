"""Export strictly validated released skills for the hosted MCP service."""

from __future__ import annotations

import argparse
import base64
import json
import subprocess
import sys
from pathlib import Path

from native_marketplace import discover_skills, parse_frontmatter, plugin_version


def publication_metadata(skill_root: Path) -> dict:
    """Require explicit skill licensing and embed bounded local icon content."""
    identifier = parse_frontmatter(skill_root / "SKILL.md").get("license")
    licence_path = skill_root / "LICENSE"
    if not isinstance(identifier, str) or not identifier.strip():
        raise ValueError("Each published skill must state its own licence identifier")
    if not licence_path.is_file() or licence_path.is_symlink():
        raise ValueError("Each published skill must include its full LICENSE file")
    text = licence_path.read_text(encoding="utf-8")
    if not 100 <= len(text.encode()) <= 32768:
        raise ValueError("Skill licence must contain 100 to 32768 bytes")
    metadata = {"licence": {"identifier": identifier, "text": text}}
    for extension, mime in (("png", "image/png"), ("svg", "image/svg+xml")):
        icon = skill_root / "assets" / f"icon.{extension}"
        if icon.is_file() and not icon.is_symlink():
            data = icon.read_bytes()
            if len(data) > 2 * 1024 * 1024:
                raise ValueError("Skill icon exceeds 2 MiB")
            metadata["icon"] = f"data:{mime};base64,{base64.b64encode(data).decode('ascii')}"
            break
    return metadata


def build(output: Path) -> None:
    """Include instructions and versions from a checked release snapshot."""
    subprocess.run([sys.executable, "scripts/validate.py"], check=True)
    catalogue = {
        name: {
            "name": name, "description": skill.description,
            "version": plugin_version(name),
            "instructions": (skill.path / "SKILL.md").read_text(),
            **publication_metadata(skill.path),
        }
        for name, skill in discover_skills().items()
    }
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(catalogue, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    build(parser.parse_args().output)
