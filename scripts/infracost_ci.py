"""Run bounded, infrastructure-only Infracost checks and annotate their PR."""

from __future__ import annotations

import argparse
import hashlib
import io
import json
import os
import platform
import re
import subprocess
import tarfile
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

REPOSITORY = "stephenlclarke/codex-marketplace"
VERSION = "2.1.12"
# Public archive digests from the official v2.1.12 GitHub release.
ARCHIVES = {
    ("Linux", "x86_64"): ("linux_amd64", "e86707e1e9bb6d3a7d1cf18aa5aa0e3d97779b0fc7281f32c4b4c07976a14d5f"),  # pragma: allowlist secret (public release checksum)
    ("Linux", "aarch64"): ("linux_arm64", "ee403afa72060fccd8ab533bb296bc94ae899460f9b2d68be9155e7944f233ea"),  # pragma: allowlist secret (public release checksum)
    ("Darwin", "arm64"): ("darwin_arm64", "1f867629852648768d52219cf5fd93c2432db46f5f6840665f6113f5e0d54aa5"),  # pragma: allowlist secret (public release checksum)
    ("Darwin", "x86_64"): ("darwin_amd64", "939d59d320a898799b4acf6301c26b2a247c63601d64537de83629317ce4c3d4"),  # pragma: allowlist secret (public release checksum)
}
MARKER = "<!-- marketplace-infracost -->"


def github(path: str, *, method: str = "GET", body: dict | None = None) -> object:
    """Use the job's repository-scoped token only with the fixed GitHub API."""
    token = os.environ.get("GITHUB_TOKEN", "")
    if not token:
        raise ValueError("A repository-scoped GITHUB_TOKEN is required")
    request = urllib.request.Request(
        f"https://api.github.com/repos/{REPOSITORY}/{path}",
        data=None if body is None else json.dumps(body).encode(),
        headers={"Authorization": f"Bearer {token}", "Accept": "application/vnd.github+json", "X-GitHub-Api-Version": "2022-11-28"},
        method=method,
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        return json.load(response)


def ensure_binary(root: Path) -> Path:
    """Verify the pinned archive and extract only its one expected executable."""
    binary = root / "build" / "tools" / f"infracost-ci-{VERSION}" / "infracost-ci"
    if binary.is_file():
        return binary
    target = ARCHIVES.get((platform.system(), platform.machine()))
    if target is None:
        raise ValueError("Unsupported Infracost CLI platform")
    name, expected = target
    url = f"https://github.com/infracost/ci/releases/download/v{VERSION}/infracost-ci_{name}.tar.gz"
    with urllib.request.urlopen(url, timeout=60) as response:
        archive = response.read((64 << 20) + 1)
    if len(archive) > 64 << 20 or hashlib.sha256(archive).hexdigest() != expected:
        raise ValueError("Infracost archive checksum or size validation failed")
    with tarfile.open(fileobj=io.BytesIO(archive), mode="r:gz") as source:
        member = source.getmember("infracost-ci")
        if not member.isfile() or member.size > 256 << 20:
            raise ValueError("Unexpected Infracost archive member")
        content = source.extractfile(member)
        if content is None:
            raise ValueError("Infracost executable is missing")
        binary.parent.mkdir(parents=True, exist_ok=True)
        binary.write_bytes(content.read())
    binary.chmod(0o755)
    return binary


def annotation(message: str, *, path: str = "infra/main.tf", line: int = 1, warning: bool = False) -> None:
    """Escape workflow commands; vendor text is data, never another command."""
    # GitHub truncates annotation messages at about 4 KiB. Put actual cost
    # changes first even when vendor policy advice makes its PR report long.
    cost_section = re.search(r"(?s)\*\*Monthly estimate.*?(?=\nThere are also|\nThis comment|\Z)", message)
    visible = message
    if len(message) > 3000 and cost_section:
        visible = cost_section[0][:2400] + "\n\nBefore account credits, tax and unmodelled usage. See the Infracost PR comment for the full report."
    escaped = visible[:3000].replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
    level = "warning" if warning else "notice"
    print(f"::{level} file={path},line={line},title=Infracost AWS cost estimate::{escaped}")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with Path(summary).open("a", encoding="utf-8") as destination:
            destination.write(f"\n### Infracost\n\n{message}\n")


def cost_environment() -> dict[str, str]:
    """Give the vendor pricing token and CI metadata, never cloud or VCS secrets."""
    keep = {"PATH", "HOME", "LANG", "TMPDIR", "SSL_CERT_FILE", "REQUESTS_CA_BUNDLE"}
    metadata = {"GITHUB_ACTIONS", "GITHUB_REPOSITORY", "GITHUB_SERVER_URL", "GITHUB_RUN_ID", "GITHUB_EVENT_NAME", "GITHUB_EVENT_PATH", "GITHUB_HEAD_REF", "GITHUB_BASE_REF", "GITHUB_REF_NAME"}
    result = {key: value for key, value in os.environ.items() if key in keep | metadata}
    result["INFRACOST_CLI_AUTHENTICATION_TOKEN"] = os.environ["INFRACOST_CLI_AUTHENTICATION_TOKEN"]
    return result


def run_vendor(arguments: list[str], root: Path) -> None:
    """Capture vendor diagnostics so flag defaults cannot disclose other tokens."""
    binary = ensure_binary(root)
    result = subprocess.run([str(binary), *arguments], env=cost_environment(), capture_output=True, text=True, check=False)
    if result.returncode:
        raise ValueError("Infracost could not complete the estimate; check its CLI token, quota and configuration")


def tree_id(path: Path) -> str:
    """Identify all committed AWS inputs without reading state or credentials."""
    return subprocess.check_output(["git", "-C", str(path), "rev-parse", "HEAD:infra"], text=True).strip()


def existing_comment(pr_number: int) -> dict | None:
    """Trust only this workflow's or the owner's marked comment for reuse."""
    for page in range(1, 11):
        comments = github(f"issues/{pr_number}/comments?per_page=100&page={page}")
        for comment in comments:
            if comment.get("user", {}).get("login") in {"github-actions[bot]", "stephenlclarke"} and comment.get("body", "").startswith(MARKER):
                return comment
        if len(comments) < 100:
            break
    return None


def changed_location(pr_number: int) -> tuple[str, int] | None:
    """Find an actual AWS diff line; non-AWS PRs never spend a pricing run."""
    for page in range(1, 31):
        files = github(f"pulls/{pr_number}/files?per_page=100&page={page}")
        aws_files = [item for item in files if item["filename"].startswith("infra/")]
        for item in aws_files:
            name = item["filename"]
            if item.get("status") != "removed" and re.fullmatch(r"infra/[A-Za-z0-9_./-]+\.tf", name):
                match = re.search(r"@@ -\d+(?:,\d+)? \+(\d+)", item.get("patch", ""))
                return name, max(1, int(match[1])) if match else 1
        if aws_files:
            return "infra/main.tf", 1
        if len(files) < 100:
            break
    return None


def annotate_pr(root: Path, base: Path, head: Path) -> None:
    """Reuse unchanged AWS input estimates, then update one comment and annotation."""
    event_path = os.environ.get("GITHUB_EVENT_PATH")
    if not event_path:
        raise ValueError("Run cost-pr through the infrastructure PR workflow")
    event = json.loads(Path(event_path).read_text())
    pr = event["pull_request"]
    number = int(pr["number"])
    location = changed_location(number)
    if location is None:
        print("No AWS input changes; no Infracost run used.")
        return
    if os.environ.get("GITHUB_ACTOR_ID") != "22142777" or pr["head"]["repo"]["id"] != 1488444792:
        annotation("Cost estimate not run: a trusted owner run is required for this AWS change. No Infracost credential was used.", path=location[0], line=location[1], warning=True)
        return
    if not os.environ.get("INFRACOST_CLI_AUTHENTICATION_TOKEN"):
        annotation("Cost estimate unavailable: configure the dedicated INFRACOST_CLI_AUTHENTICATION_TOKEN Actions secret. No pricing run was used and no zero-cost estimate is implied.", path=location[0], line=location[1], warning=True)
        return
    period = datetime.now(timezone.utc).strftime("%Y-%m")
    fingerprint = f"<!-- infracost-inputs:{period}:{tree_id(base)}:{tree_id(head)} -->"
    previous = existing_comment(number)
    if previous and fingerprint in previous["body"]:
        annotation(previous["body"] + "\n\nReused: AWS inputs are unchanged; no additional Infracost run used.", path=location[0], line=location[1])
        return
    report = root / "build" / "infracost-comment.md"
    report.parent.mkdir(parents=True, exist_ok=True)
    run_vendor([
        "diff", "--base-path", str(base), "--head-path", str(head),
        "--repo-url", f"https://github.com/{REPOSITORY}", "--pr-number", str(number),
        "--pr-url", pr["html_url"], "--pr-author", pr["user"]["login"],
        "--pr-title", pr["title"], "--comment-out-file", str(report),
    ], root)
    text = report.read_text(encoding="utf-8")
    for key in ["INFRACOST_CLI_AUTHENTICATION_TOKEN", "GITHUB_TOKEN", "GH_TOKEN", "GITLAB_TOKEN"]:
        value = os.environ.get(key)
        if value:
            text = text.replace(value, "[redacted]")
    body = f"{MARKER}\n{fingerprint}\n\n{text}\n\nEstimates are before account credits, tax and unmodelled usage."
    if previous:
        github(f"issues/comments/{int(previous['id'])}", method="PATCH", body={"body": body[:65_000]})
    else:
        github(f"issues/{number}/comments", method="POST", body={"body": body[:65_000]})
    annotation(body, path=location[0], line=location[1])


def baseline(root: Path) -> None:
    """Run only after a successful deployment with actual managed-resource changes."""
    if os.environ.get("AWS_DEPLOYMENT_CHANGED") != "true":
        print("No AWS resource changes deployed; no Infracost run used.")
        return
    if not os.environ.get("INFRACOST_CLI_AUTHENTICATION_TOKEN"):
        annotation("Deployment cost baseline unavailable: configure the dedicated Infracost CLI token. No pricing run used.", warning=True)
        return
    run_vendor(["scan", "--path", str(root)], root)
    annotation("Updated the AWS deployment cost baseline in Infracost. This used one pricing run.")


def plan_summary(plan: Path) -> None:
    """Inspect sensitive plan JSON in memory and emit only a change boolean."""
    result = subprocess.run(["terraform", "-chdir=infra", "show", "-json", str(plan.resolve())], capture_output=True, text=True, check=False)
    if result.returncode:
        raise ValueError("Cannot inspect the saved deployment plan")
    changes = json.loads(result.stdout).get("resource_changes", [])
    changed = any(item.get("mode") == "managed" and item.get("change", {}).get("actions") not in (["no-op"], ["read"]) for item in changes)
    output = os.environ.get("GITHUB_OUTPUT")
    if output:
        with Path(output).open("a", encoding="utf-8") as destination:
            destination.write(f"aws_changes={'true' if changed else 'false'}\n")
    print(f"AWS deployment contains managed-resource changes: {str(changed).lower()}")


def main() -> None:
    """Expose Makefile operations without printing credentials or plan contents."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=["pr", "baseline", "plan-summary"])
    parser.add_argument("--plan", type=Path, default=Path("build/infra.tfplan"))
    args = parser.parse_args()
    root = Path.cwd().resolve()
    try:
        if args.operation == "pr":
            annotate_pr(root, Path(os.environ["COST_BASE_PATH"]).resolve(), Path(os.environ["COST_HEAD_PATH"]).resolve())
        elif args.operation == "baseline":
            baseline(root)
        else:
            plan_summary(args.plan)
    except (OSError, ValueError, KeyError, subprocess.SubprocessError):
        parser.exit(1, "Infracost check failed; credential values and plan content were suppressed.\n")


if __name__ == "__main__":
    main()
