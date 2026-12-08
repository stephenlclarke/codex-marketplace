"""Export strictly validated released skills for the hosted MCP service."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

from native_marketplace import discover_skills, plugin_version


def build(output: Path) -> None:
    """Include instructions and versions from a checked release snapshot."""
    subprocess.run([sys.executable, "scripts/validate.py"], check=True)
    catalogue = {
        name: {
            "name": name, "description": skill.description,
            "version": plugin_version(name),
            "instructions": (skill.path / "SKILL.md").read_text(),
        }
        for name, skill in discover_skills().items()
    }
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(catalogue, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    build(parser.parse_args().output)
