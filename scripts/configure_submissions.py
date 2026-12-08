"""Store the owner-installed submission App in one AWS SecureString parameter."""

from __future__ import annotations

import argparse
import json
import os
import stat
import subprocess
import tempfile
from pathlib import Path

ACCOUNT_ID = "426770175389"
REGION = "eu-north-1"
PARAMETER = "/personal-marketplace/github-app"


def store(app_id: int, installation_id: int, private_key: Path) -> None:
    """Validate local inputs and target identity before sending the App to SSM."""
    if app_id <= 0 or installation_id <= 0:
        raise ValueError("App and installation IDs must be positive integers")
    metadata = private_key.lstat()
    if not stat.S_ISREG(metadata.st_mode) or stat.S_IMODE(metadata.st_mode) & 0o077:
        raise ValueError("Use a regular private-key file readable only by its owner")
    if not 100 <= metadata.st_size <= 8192:
        raise ValueError("Unexpected App private-key file size")
    checked = subprocess.run(
        ["openssl", "pkey", "-in", str(private_key), "-check", "-noout"],
        capture_output=True,
        check=False,
    )
    if checked.returncode:
        raise ValueError("The App private key is not valid")
    identity = subprocess.run(
        ["aws", "sts", "get-caller-identity", "--query", "Account", "--output", "text"],
        capture_output=True,
        text=True,
        check=False,
    )
    if identity.returncode or identity.stdout.strip() != ACCOUNT_ID:
        raise ValueError("Select the authorised personal AWS account before storing credentials")
    value = json.dumps({
        "app_id": app_id,
        "installation_id": installation_id,
        "private_key": private_key.read_text(encoding="utf-8"),
    })
    if len(value.encode()) > 4096:
        raise ValueError("App configuration exceeds the standard parameter limit")
    # The temporary file is mode 0600. Key material never enters argv or logs.
    with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8") as source:
        source.write(value)
        source.flush()
        result = subprocess.run(
            [
                "aws", "ssm", "put-parameter", "--name", PARAMETER,
                "--type", "SecureString", "--tier", "Standard", "--overwrite",
                "--value", f"file://{source.name}", "--region", REGION,
            ],
            capture_output=True,
            check=False,
        )
    if result.returncode:
        raise ValueError("AWS rejected the submission-App configuration")


def main() -> None:
    """Read only explicit operator inputs; this is not an MCP tool."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app-id", type=int, default=os.environ.get("SUBMISSION_APP_ID"))
    parser.add_argument("--installation-id", type=int, default=os.environ.get("SUBMISSION_INSTALLATION_ID"))
    parser.add_argument("--private-key", type=Path, default=os.environ.get("SUBMISSION_KEY_FILE"))
    arguments = parser.parse_args()
    if not arguments.app_id or not arguments.installation_id or not arguments.private_key:
        parser.error("App ID, installation ID and private-key file are required")
    try:
        store(arguments.app_id, arguments.installation_id, arguments.private_key)
    except (OSError, ValueError) as error:
        parser.exit(1, f"Submission App setup failed: {error}\n")
    print("Stored the submission App in the personal account's SecureString parameter.")


if __name__ == "__main__":
    main()
