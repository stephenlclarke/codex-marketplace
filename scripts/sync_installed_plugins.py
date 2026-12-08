#!/usr/bin/env python3
"""Safely synchronise selected and already-installed marketplace plugins."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any, Callable


MARKETPLACE = "codex-marketplace"
IDENTIFIER = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*$")
IGNORED_CACHE_DIRECTORIES = {"__pycache__"}


@dataclass(frozen=True)
class SyncItem:
    name: str
    action: str
    installed_version: str | None
    published_version: str | None
    reason: str


Runner = Callable[..., object]


def reject_duplicate_fields(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    value: dict[str, Any] = {}
    for key, item in pairs:
        if key in value:
            raise ValueError(f"duplicate JSON field: {key}")
        value[key] = item
    return value


def load_json(path: Path) -> dict[str, Any]:
    try:
        value = json.loads(
            path.read_text(encoding="utf-8"),
            object_pairs_hook=reject_duplicate_fields,
        )
    except (OSError, json.JSONDecodeError, ValueError) as error:
        raise ValueError(f"{path} contains invalid JSON: {error}") from error
    if not isinstance(value, dict):
        raise ValueError(f"{path} must contain a JSON object")
    return value


def semantic_version(value: object, label: str) -> tuple[int, int, int]:
    if not isinstance(value, str):
        raise ValueError(f"{label} has no semantic version")
    parts = value.split(".")
    if len(parts) != 3 or any(not part.isdigit() for part in parts):
        raise ValueError(f"{label} has invalid semantic version {value}")
    return int(parts[0]), int(parts[1]), int(parts[2])


def records(payload: object, key: str) -> list[dict[str, object]]:
    if not isinstance(payload, dict) or not isinstance(payload.get(key), list):
        raise ValueError(f"codex plugin output is missing {key}")
    values = payload[key]
    if any(not isinstance(value, dict) for value in values):
        raise ValueError(f"codex plugin output contains an invalid {key} entry")
    return values


def run_codex(codex: str, codex_home: Path, *arguments: str) -> object:
    environment = os.environ.copy()
    environment["CODEX_HOME"] = str(codex_home)
    result = subprocess.run(
        [codex, "plugin", *arguments, "--json"],
        capture_output=True,
        text=True,
        check=False,
        env=environment,
    )
    if result.returncode:
        detail = (result.stderr or result.stdout).strip()
        raise ValueError(f"codex plugin {' '.join(arguments)} failed: {detail}")
    try:
        return json.loads(result.stdout)
    except json.JSONDecodeError as error:
        raise ValueError(
            f"codex plugin {' '.join(arguments)} returned invalid JSON"
        ) from error


def published_plugins(root: Path) -> tuple[dict[str, str], dict[str, str]]:
    marketplace_path = root / ".agents/plugins/marketplace.json"
    retirement_path = root / ".agents/plugins/deprecations.json"
    marketplace = load_json(marketplace_path)
    if marketplace.get("name") != MARKETPLACE:
        raise ValueError(f"{marketplace_path} is not the {MARKETPLACE} marketplace")
    raw_plugins = marketplace.get("plugins")
    if not isinstance(raw_plugins, list):
        raise ValueError("marketplace index is missing plugins")

    active: dict[str, str] = {}
    for entry in raw_plugins:
        if not isinstance(entry, dict):
            raise ValueError("marketplace index contains an invalid plugin")
        name = entry.get("name")
        if not isinstance(name, str) or IDENTIFIER.fullmatch(name) is None:
            raise ValueError("marketplace index contains an invalid plugin name")
        if name in active:
            raise ValueError(f"marketplace index contains duplicate plugin {name}")
        manifest = load_json(root / "plugins" / name / "plugin.json")
        if manifest.get("name") != name:
            raise ValueError(f"published manifest name does not match {name}")
        version = manifest.get("version")
        semantic_version(version, f"published plugin {name}")
        active[name] = str(version)

    retirements = load_json(retirement_path)
    if retirements.get("marketplace") != MARKETPLACE:
        raise ValueError("retirement record has the wrong marketplace")
    raw_retired = retirements.get("plugins")
    if not isinstance(raw_retired, list):
        raise ValueError("retirement record is missing plugins")
    retired: dict[str, str] = {}
    for entry in raw_retired:
        if not isinstance(entry, dict):
            raise ValueError("retirement record contains an invalid plugin")
        name = entry.get("name")
        version = entry.get("lastVersion")
        if (
            not isinstance(name, str)
            or IDENTIFIER.fullmatch(name) is None
            or not isinstance(version, str)
            or entry.get("lastTag") != f"skill/{name}/v{version}"
        ):
            raise ValueError("retirement record contains invalid release details")
        semantic_version(version, f"retired plugin {name}")
        if name in retired:
            raise ValueError(f"retirement record contains duplicate plugin {name}")
        if name in active:
            raise ValueError(f"active plugin is marked as retired: {name}")
        retired[name] = version
    return active, retired


def installed_plugins(payload: object) -> dict[str, dict[str, object]]:
    installed: dict[str, dict[str, object]] = {}
    for entry in records(payload, "installed"):
        if entry.get("marketplaceName") != MARKETPLACE:
            continue
        name = entry.get("name")
        if not isinstance(name, str) or IDENTIFIER.fullmatch(name) is None:
            raise ValueError("installed plugin has an invalid name")
        if name in installed:
            raise ValueError(f"Codex reports duplicate installed plugin {name}")
        if entry.get("installed") is not True:
            raise ValueError(f"Codex reports {name} as installed without installed=true")
        semantic_version(entry.get("version"), f"installed plugin {name}")
        if not isinstance(entry.get("enabled"), bool):
            raise ValueError(f"installed plugin {name} has no enabled state")
        installed[name] = entry
    return installed


def plugin_file_hashes(root: Path) -> dict[str, tuple[str, int]]:
    if root.is_symlink() or not root.is_dir():
        raise ValueError(f"plugin content is not a real directory: {root}")
    hashes: dict[str, tuple[str, int]] = {}
    for current, directories, files in os.walk(root, topdown=True, followlinks=False):
        current_root = Path(current)
        for directory in list(directories):
            path = current_root / directory
            if path.is_symlink():
                raise ValueError(f"plugin content contains a symbolic link: {path}")
            if directory in IGNORED_CACHE_DIRECTORIES:
                directories.remove(directory)
        for filename in files:
            path = current_root / filename
            if path.is_symlink():
                raise ValueError(f"plugin content contains a symbolic link: {path}")
            if not path.is_file():
                raise ValueError(f"plugin content contains an invalid file: {path}")
            digest = hashlib.sha256()
            with path.open("rb") as handle:
                for chunk in iter(lambda: handle.read(1024 * 1024), b""):
                    digest.update(chunk)
            executable_mode = path.stat().st_mode & 0o111
            hashes[path.relative_to(root).as_posix()] = (
                digest.hexdigest(),
                executable_mode,
            )
    return hashes


def content_drift_reason(published_root: Path, cached_root: Path) -> str | None:
    published = plugin_file_hashes(published_root)
    cached = plugin_file_hashes(cached_root)
    missing = sorted(published.keys() - cached.keys())
    changed = sorted(
        path for path in published.keys() & cached.keys() if published[path] != cached[path]
    )
    unexpected = sorted(cached.keys() - published.keys())
    differences = []
    for label, paths in (
        ("missing", missing),
        ("changed", changed),
        ("unexpected", unexpected),
    ):
        if paths:
            displayed = ", ".join(paths[:3])
            remainder = len(paths) - 3
            if remainder > 0:
                displayed += f" and {remainder} more"
            differences.append(f"{label}: {displayed}")
    return "; ".join(differences) or None


def cached_plugins(codex_home: Path) -> dict[str, dict[str, object]]:
    cache_root = codex_home / "plugins" / "cache" / MARKETPLACE
    if not cache_root.exists():
        return {}
    if cache_root.is_symlink() or not cache_root.is_dir():
        raise ValueError(f"Codex plugin cache is not a real directory: {cache_root}")
    cached: dict[str, dict[str, object]] = {}
    for plugin_root in sorted(cache_root.iterdir()):
        name = plugin_root.name
        if (
            plugin_root.is_symlink()
            or not plugin_root.is_dir()
            or IDENTIFIER.fullmatch(name) is None
        ):
            raise ValueError(f"Codex plugin cache contains an invalid entry: {name}")
        versions: list[tuple[tuple[int, int, int], str]] = []
        for version_root in sorted(plugin_root.iterdir()):
            if version_root.is_symlink() or not version_root.is_dir():
                raise ValueError(f"Codex plugin cache contains an invalid version for {name}")
            parsed = semantic_version(version_root.name, f"cached plugin {name}")
            versions.append((parsed, version_root.name))
        if not versions:
            raise ValueError(f"Codex plugin cache contains no version for {name}")
        cached[name] = {
            "name": name,
            "version": max(versions)[1],
            "installed": True,
            "enabled": None,
            "cachedOnly": True,
            "cachedVersions": [version for _, version in versions],
        }
    return cached


def plugin_inventory(
    payload: object,
    codex_home: Path,
    published_root: Path | None = None,
    active: dict[str, str] | None = None,
) -> dict[str, dict[str, object]]:
    installed = installed_plugins(payload)
    cached = cached_plugins(codex_home)
    for name, entry in cached.items():
        installed.setdefault(name, entry)
    if published_root is None or active is None:
        return installed
    for name, entry in installed.items():
        published_version = active.get(name)
        if (
            entry.get("cachedOnly") is True
            or published_version is None
            or entry.get("version") != published_version
        ):
            continue
        cached_root = (
            codex_home
            / "plugins"
            / "cache"
            / MARKETPLACE
            / name
            / published_version
        )
        if not cached_root.exists():
            reason = f"installed cache is missing version {published_version}"
        else:
            reason = content_drift_reason(
                published_root / "plugins" / name,
                cached_root,
            )
        entry["contentDrift"] = reason is not None
        if reason is not None:
            entry["contentDriftReason"] = reason
    return installed


def build_plan(
    active: dict[str, str],
    retired: dict[str, str],
    installed: dict[str, dict[str, object]],
    requested: list[str],
) -> list[SyncItem]:
    requested_names = set(requested)
    for name in requested_names:
        if IDENTIFIER.fullmatch(name) is None:
            raise ValueError(f"requested plugin name is invalid: {name}")
        if name not in active:
            if name in retired:
                raise ValueError(f"requested plugin has been retired: {name}")
            raise ValueError(f"requested plugin is not published: {name}")

    plan: list[SyncItem] = []
    for name, entry in sorted(installed.items()):
        installed_version = entry["version"]
        if entry["enabled"] is not True:
            reason = (
                "plugin is present only in the cache; enabled state is unknown"
                if entry.get("cachedOnly") is True
                else "plugin is disabled; preserving that local choice"
            )
            plan.append(
                SyncItem(
                    name,
                    "Review",
                    installed_version,
                    active.get(name),
                    reason,
                )
            )
            continue
        if name not in active:
            if name in retired:
                installed_semver = semantic_version(
                    installed_version,
                    f"installed plugin {name}",
                )
                retired_version = retired[name]
                retired_semver = semantic_version(
                    retired_version,
                    f"retired plugin {name}",
                )
                if installed_semver > retired_semver:
                    plan.append(
                        SyncItem(
                            name,
                            "Review",
                            installed_version,
                            None,
                            f"installed version is newer than retirement record {retired_version}",
                        )
                    )
                else:
                    plan.append(
                        SyncItem(
                            name,
                            "RemoveDeprecated",
                            installed_version,
                            None,
                            f"retired after {retired_version}",
                        )
                    )
            else:
                plan.append(
                    SyncItem(
                        name,
                        "Review",
                        installed_version,
                        None,
                        "not published and has no confirmed retirement record",
                    )
                )
            continue

        published_version = active[name]
        if entry.get("cachedOnly") is True:
            plan.append(
                SyncItem(
                    name,
                    "Review",
                    installed_version,
                    published_version,
                    "cached plugin is not reported by Codex as installed",
                )
            )
            continue
        installed_semver = semantic_version(installed_version, f"installed plugin {name}")
        published_semver = semantic_version(published_version, f"published plugin {name}")
        if installed_semver < published_semver:
            action = "Upgrade"
            reason = "a newer marketplace release is available"
        elif installed_semver > published_semver:
            action = "InstalledNewer"
            reason = "local version is newer; automatic downgrade is blocked"
        elif entry.get("contentDrift") is True:
            action = "RefreshCache"
            detail = entry.get("contentDriftReason")
            reason = (
                f"installed cache differs from published content ({detail})"
                if isinstance(detail, str)
                else "installed cache differs from published content"
            )
        else:
            action = "Current"
            reason = "installed version matches the marketplace"
        plan.append(
            SyncItem(name, action, installed_version, published_version, reason)
        )

    for name in sorted(requested_names - set(installed)):
        plan.append(
            SyncItem(
                name,
                "Install",
                None,
                active[name],
                "explicitly requested",
            )
        )
    return sorted(plan, key=lambda item: item.name)


def install_with_retry(runner: Runner, plugin_id: str) -> None:
    try:
        runner("add", plugin_id)
    except ValueError:
        try:
            runner("add", plugin_id)
        except ValueError as error:
            raise ValueError(
                f"installation failed twice and {plugin_id} is not installed"
            ) from error


def apply_plan(plan: list[SyncItem], runner: Runner) -> None:
    reviews = [item.name for item in plan if item.action == "Review"]
    if reviews:
        raise ValueError(
            "manual review is required before making changes: " + ", ".join(reviews)
        )
    for item in plan:
        plugin_id = f"{item.name}@{MARKETPLACE}"
        if item.action in {"Upgrade", "Install", "RefreshCache"}:
            install_with_retry(runner, plugin_id)
        elif item.action == "RemoveDeprecated":
            runner("remove", plugin_id)


def verify_plan(plan: list[SyncItem], installed: dict[str, dict[str, object]]) -> None:
    for item in plan:
        if item.action == "RemoveDeprecated":
            if item.name in installed:
                raise ValueError(f"retired plugin remains installed: {item.name}")
            continue
        if item.action in {"Current", "Upgrade", "Install", "RefreshCache"}:
            entry = installed.get(item.name)
            if entry is None or entry.get("version") != item.published_version:
                raise ValueError(
                    f"plugin did not reach published version {item.published_version}: "
                    f"{item.name}"
                )
            if entry.get("enabled") is not True:
                raise ValueError(f"plugin is not enabled after synchronisation: {item.name}")
            if entry.get("contentDrift") is True:
                raise ValueError(
                    f"plugin cache still differs from published content: {item.name}"
                )
        elif item.action == "InstalledNewer":
            entry = installed.get(item.name)
            if entry is None or entry.get("version") != item.installed_version:
                raise ValueError(f"newer local plugin changed unexpectedly: {item.name}")


def print_plan(plan: list[SyncItem], applied: bool, json_output: bool) -> None:
    if json_output:
        print(
            json.dumps(
                {
                    "marketplace": MARKETPLACE,
                    "applied": applied,
                    "plugins": [asdict(item) for item in plan],
                },
                indent=2,
            )
        )
        return
    print("Community marketplace synchronisation plan")
    if not plan:
        print("No Community marketplace skills are installed or requested.")
        return
    for item in plan:
        versions = item.installed_version or "not installed"
        if item.published_version is not None:
            versions += f" -> {item.published_version}"
        print(f"- {item.action}: {item.name} ({versions}) - {item.reason}")
    if applied:
        changed = sum(
            item.action in {"Upgrade", "Install", "RefreshCache", "RemoveDeprecated"}
            for item in plan
        )
        print(f"Synchronisation complete: {changed} change(s) applied and verified.")
    else:
        print("No changes were made. Use --apply to apply this plan.")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--codex", default="codex")
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--codex-home", type=Path)
    parser.add_argument("--install", action="append", default=[])
    parser.add_argument("--apply", action="store_true")
    parser.add_argument("--json", action="store_true")
    arguments = parser.parse_args()
    try:
        root = arguments.root.resolve()
        active, retired = published_plugins(root)
        codex_home = (
            arguments.codex_home
            or Path(os.environ.get("CODEX_HOME", Path.home() / ".codex"))
        ).resolve()
        runner = lambda *values: run_codex(arguments.codex, codex_home, *values)
        installed = plugin_inventory(runner("list"), codex_home, root, active)
        plan = build_plan(active, retired, installed, arguments.install)
        if arguments.apply:
            apply_plan(plan, runner)
            verify_plan(
                plan,
                plugin_inventory(runner("list"), codex_home, root, active),
            )
        print_plan(plan, arguments.apply, arguments.json)
        return 0
    except (OSError, ValueError) as error:
        print(f"MARKETPLACE SYNC FAILED: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
