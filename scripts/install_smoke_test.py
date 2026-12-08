#!/usr/bin/env python3
"""Install and remove every marketplace plugin using an isolated Codex home."""

from __future__ import annotations

import argparse
import json
import os
import stat
import subprocess
import sys
import tempfile
from pathlib import Path

from native_marketplace import ROOT, load_json

MARKETPLACE = "codex-marketplace"


def run(codex: str, root: Path, environment: dict[str, str], *arguments: str) -> object:
    result = subprocess.run(
        [codex, "plugin", *arguments, "--json"],
        cwd=root,
        env=environment,
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode:
        raise ValueError(
            f"codex plugin {' '.join(arguments)} failed:\n{result.stdout}{result.stderr}"
        )
    try:
        return json.loads(result.stdout)
    except json.JSONDecodeError as error:
        raise ValueError(
            f"codex plugin {' '.join(arguments)} returned invalid JSON"
        ) from error


def entries(payload: object, key: str) -> list[dict[str, object]]:
    if not isinstance(payload, dict) or not isinstance(payload.get(key), list):
        raise ValueError(f"codex plugin output is missing {key}")
    return [entry for entry in payload[key] if isinstance(entry, dict)]


def run_synchroniser(
    codex: str,
    root: Path,
    environment: dict[str, str],
    plugin_name: str,
    expected_action: str = "Current",
    apply: bool = False,
) -> None:
    command = [
        sys.executable,
        str(root / "scripts/sync_installed_plugins.py"),
        "--codex",
        codex,
        "--root",
        str(root),
        "--install",
        plugin_name,
        "--json",
    ]
    if apply:
        command.append("--apply")
    result = subprocess.run(
        command,
        cwd=root,
        env=environment,
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode:
        raise ValueError(f"marketplace synchronisation plan failed:\n{result.stderr}")
    try:
        payload = json.loads(result.stdout)
    except json.JSONDecodeError as error:
        raise ValueError(
            "marketplace synchronisation plan returned invalid JSON"
        ) from error
    plugins = payload.get("plugins") if isinstance(payload, dict) else None
    if not isinstance(plugins, list) or not any(
        isinstance(entry, dict)
        and entry.get("name") == plugin_name
        and entry.get("action") == expected_action
        for entry in plugins
    ):
        raise ValueError(
            f"synchronisation did not recognise installed plugin {plugin_name}"
        )


def exercise_content_drift(
    installed: dict[str, object],
    environment: dict[str, str],
    codex: str,
    root: Path,
    plugin_name: str,
) -> None:
    installed_path = installed.get("installedPath")
    if not isinstance(installed_path, str):
        raise ValueError("installation did not return the installed path")
    cache_root = (
        Path(environment["CODEX_HOME"]) / "plugins/cache" / MARKETPLACE
    ).resolve()
    cache_manifest = (Path(installed_path) / "plugin.json").resolve()
    if not cache_manifest.is_relative_to(cache_root):
        raise ValueError("installed plugin path is outside the isolated cache")
    cache_manifest.write_text(
        cache_manifest.read_text(encoding="utf-8") + "\n",
        encoding="utf-8",
    )
    run_synchroniser(
        codex,
        root,
        environment,
        plugin_name,
        expected_action="RefreshCache",
        apply=True,
    )
    run_synchroniser(codex, root, environment, plugin_name)

    cache_manifest.chmod(cache_manifest.stat().st_mode | stat.S_IXUSR)
    run_synchroniser(
        codex,
        root,
        environment,
        plugin_name,
        expected_action="RefreshCache",
        apply=True,
    )
    run_synchroniser(codex, root, environment, plugin_name)


def marketplace_plugin_ids(root: Path) -> list[str]:
    marketplace_path = root / ".agents/plugins/marketplace.json"
    marketplace = load_json(marketplace_path)
    plugins = marketplace.get("plugins")
    if not isinstance(plugins, list):
        raise ValueError("marketplace index is missing plugins")
    names = [entry.get("name") for entry in plugins if isinstance(entry, dict)]
    if len(names) != len(plugins) or not all(isinstance(name, str) for name in names):
        raise ValueError("marketplace index contains an invalid plugin name")
    return [f"{name}@{MARKETPLACE}" for name in names]


def _exercise_plugin(
    codex: str, root: Path, environment: dict[str, str], plugin_id: str
) -> None:
    installed = run(codex, root, environment, "add", plugin_id)
    if not isinstance(installed, dict) or installed.get("pluginId") != plugin_id:
        raise ValueError(
            f"installation did not return the expected plugin: {plugin_id}"
        )

    listed = run(codex, root, environment, "list")
    if not any(
        entry.get("pluginId") == plugin_id and entry.get("installed") is True
        for entry in entries(listed, "installed")
    ):
        raise ValueError(f"installed plugin is not discoverable: {plugin_id}")

    run_synchroniser(
        codex,
        root,
        environment,
        plugin_id.split("@", 1)[0],
    )

    exercise_content_drift(
        installed,
        environment,
        codex,
        root,
        plugin_id.split("@", 1)[0],
    )

    removed = run(codex, root, environment, "remove", plugin_id)
    if not isinstance(removed, dict) or removed.get("pluginId") != plugin_id:
        raise ValueError(f"removal did not return the expected plugin: {plugin_id}")

    after_removal = run(codex, root, environment, "list")
    if any(
        entry.get("pluginId") == plugin_id
        for entry in entries(after_removal, "installed")
    ):
        raise ValueError(f"plugin remains installed after removal: {plugin_id}")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--codex", default="codex")
    parser.add_argument("--root", type=Path, default=ROOT)
    arguments = parser.parse_args()
    try:
        root = arguments.root.resolve()
        plugin_ids = marketplace_plugin_ids(root)
        with tempfile.TemporaryDirectory(prefix="codex-plugin-smoke-") as directory:
            isolated_root = Path(directory)
            environment = os.environ.copy()
            environment["HOME"] = str(isolated_root / "home")
            environment["CODEX_HOME"] = str(isolated_root / "codex")
            Path(environment["HOME"]).mkdir()
            Path(environment["CODEX_HOME"]).mkdir()

            added = run(
                arguments.codex,
                root,
                environment,
                "marketplace",
                "add",
                str(root),
            )
            if (
                not isinstance(added, dict)
                or added.get("marketplaceName") != MARKETPLACE
            ):
                raise ValueError(
                    "marketplace registration did not return the expected name"
                )

            marketplaces = run(
                arguments.codex, root, environment, "marketplace", "list"
            )
            if not any(
                entry.get("name") == MARKETPLACE
                for entry in entries(marketplaces, "marketplaces")
            ):
                raise ValueError("registered marketplace is not discoverable")

            available = run(arguments.codex, root, environment, "list", "--available")
            available_ids = {
                entry.get("pluginId") for entry in entries(available, "available")
            }
            missing = [
                plugin_id for plugin_id in plugin_ids if plugin_id not in available_ids
            ]
            if missing:
                raise ValueError(
                    "plugins are not discoverable before installation: "
                    + ", ".join(missing)
                )

            for plugin_id in plugin_ids:
                _exercise_plugin(arguments.codex, root, environment, plugin_id)

            run(
                arguments.codex, root, environment, "marketplace", "remove", MARKETPLACE
            )
        print(
            "Install smoke test passed: marketplace added and "
            f"{len(plugin_ids)} plugin(s) installed, discovered and removed"
        )
        return 0
    except (OSError, ValueError) as error:
        print(f"INSTALL SMOKE TEST FAILED: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
