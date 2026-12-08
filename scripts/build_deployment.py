"""Build an initial deployment catalogue without writing generated source files."""

from __future__ import annotations

import shutil
import sys
import tempfile
from pathlib import Path

from candidate_check import ROOT, ignored, run


def main() -> None:
    """Strictly generate and validate a temporary snapshot for the first deploy."""
    with tempfile.TemporaryDirectory(prefix="marketplace-deploy-") as directory:
        candidate = Path(directory) / "marketplace"
        shutil.copytree(ROOT, candidate, symlinks=True, ignore=ignored)
        run(candidate, sys.executable, "scripts/prepare_release.py", "--bootstrap", "--apply")
        run(candidate, sys.executable, "scripts/build_catalogue.py", "--output", "build/catalogue.json")
        (ROOT / "build").mkdir(exist_ok=True)
        shutil.copyfile(candidate / "build/catalogue.json", ROOT / "build/catalogue.json")


if __name__ == "__main__":
    main()
