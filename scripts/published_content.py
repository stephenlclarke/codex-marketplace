"""Compare generated packages with their immutable published skill tags."""

from __future__ import annotations

import stat
import subprocess
from pathlib import Path


def git(repository: Path, *arguments: str) -> str:
    """Run a read-only Git operation or fail with its diagnostic."""
    result = subprocess.run(
        ["git", *arguments], cwd=repository, capture_output=True,
        text=True, check=False,
    )
    if result.returncode:
        raise ValueError(result.stderr.strip())
    return result.stdout


def package_changed(repository: Path, identifier: str, version: str) -> bool:
    """Compare all shipped bytes and Git executable modes with a release tag."""
    prefix = f"plugins/{identifier}/"
    tag = f"refs/tags/skill/{identifier}/v{version}"
    listing = git(repository, "ls-tree", "-r", "-z", tag, "--", prefix)
    published: dict[str, tuple[str, str]] = {}
    for record in listing.split("\0"):
        if not record:
            continue
        metadata, name = record.split("\t", 1)
        mode, kind, digest = metadata.split()
        if kind != "blob":
            raise ValueError(f"{tag} contains a non-file entry: {name}")
        published[name] = (mode, digest)
    if not published:
        raise ValueError(f"{tag} contains no published package for {identifier}")

    generated: dict[str, tuple[str, str]] = {}
    for path in sorted((repository / prefix).rglob("*")):
        if path.is_symlink():
            raise ValueError(f"generated package contains a non-file: {path}")
        if path.is_dir():
            continue
        if not path.is_file():
            raise ValueError(f"generated package contains a non-file: {path}")
        mode = "100755" if path.stat().st_mode & stat.S_IXUSR else "100644"
        digest = git(
            repository, "hash-object", "--no-filters", "--", str(path),
        ).strip()
        generated[path.relative_to(repository).as_posix()] = (mode, digest)
    return generated != published
