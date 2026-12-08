"""Verify public HTTPS and authenticated MCP tools without exporting the token."""

from __future__ import annotations

import json
import subprocess
import time
import urllib.error
import urllib.request


REMOTE_CHECK = r'''set -eu
cloud-init status --wait
systemctl is-active marketplace caddy amazon-cloudwatch-agent
python3 - <<'PY'
import json
from pathlib import Path
import time
import urllib.error
import urllib.request

env = dict(line.split('=', 1) for line in Path('/etc/marketplace.env').read_text().splitlines())
hostname = env['MARKETPLACE_PUBLIC_HOST']
base = 'https://' + hostname
# Allow certificate issuance, edge propagation and the previous DNS TTL to expire.
deadline = time.monotonic() + 900
while True:
    try:
        with urllib.request.urlopen(base + '/health', timeout=15) as response:
            assert json.load(response) == {'status': 'ok'}
        break
    except (OSError, AssertionError):
        if time.monotonic() >= deadline:
            raise
        time.sleep(5)
with urllib.request.urlopen(base + '/.well-known/oauth-protected-resource', timeout=15) as response:
    metadata = json.load(response)
assert metadata['resource'] == base + '/mcp'
assert metadata['authorization_servers'] == [env['MARKETPLACE_ISSUER']]
assert env['MARKETPLACE_CLIENT_IDS'] in metadata['oauth_client_ids']
request = urllib.request.Request('http://127.0.0.1:8000/mcp', data=b'{}', headers={
    'Host': hostname, 'Authorization': 'Bearer not-a-token',
    'Content-Type': 'application/json', 'Accept': 'application/json, text/event-stream'})
try:
    urllib.request.urlopen(request, timeout=15)
except urllib.error.HTTPError as error:
    assert error.code == 401
    assert 'oauth-protected-resource' in error.headers['WWW-Authenticate']
else:
    raise AssertionError('Invalid credential was accepted')
records = Path('/var/log/marketplace/audit.jsonl').read_text().splitlines()
assert any(json.loads(line).get('http_status') == 401 for line in records)
assert all('not-a-token' not in line for line in records)
print('Verified origin services, public HTTPS, OAuth discovery, invalid-token rejection and audit recording')
print('Interactive owner sign-in and passkey enrolment require the user; no connected session is claimed by this check')
PY
'''


def command(*arguments: str) -> str:
    """Read a tool result, surfacing failures without command-line credentials."""
    return subprocess.check_output(arguments, text=True).strip()


def main() -> None:
    """Wait for bootstrap, check tools on the host and check public auth locally."""
    outputs = json.loads(command("terraform", "-chdir=infra", "output", "-json"))
    instance = outputs["instance_id"]["value"]
    endpoint = outputs["mcp_url"]["value"]
    ready_deadline = time.monotonic() + 300
    while time.monotonic() < ready_deadline:
        information = json.loads(command(
            "aws", "ssm", "describe-instance-information", "--region", "eu-north-1",
            "--filters", f"Key=InstanceIds,Values={instance}", "--output", "json",
        ))
        if any(item["PingStatus"] == "Online" for item in information["InstanceInformationList"]):
            break
        time.sleep(5)
    else:
        raise TimeoutError("Instance did not register with Session Manager")
    invocation = json.loads(command(
        "aws", "ssm", "send-command", "--region", "eu-north-1",
        "--instance-ids", instance, "--document-name", "AWS-RunShellScript",
        "--parameters", json.dumps({"commands": [REMOTE_CHECK], "executionTimeout": ["1200"]}),
        "--output", "json",
    ))["Command"]["CommandId"]
    deadline = time.monotonic() + 1260
    while time.monotonic() < deadline:
        response = json.loads(command(
            "aws", "ssm", "get-command-invocation", "--region", "eu-north-1",
            "--command-id", invocation, "--instance-id", instance, "--output", "json",
        ))
        status = response["Status"]
        if status == "Success":
            print(response["StandardOutputContent"].strip())
            break
        if status not in {"Pending", "InProgress", "Delayed"}:
            raise RuntimeError(f"Service check {status}: {response['StandardErrorContent']}")
        time.sleep(5)
    else:
        raise TimeoutError("Service check did not finish")
    health = endpoint.removesuffix("/mcp") + "/health"
    with urllib.request.urlopen(health, timeout=15) as response:
        assert json.load(response) == {"status": "ok"}
        assert response.headers.get("Strict-Transport-Security") == "max-age=31536000"
        assert response.headers.get("X-Content-Type-Options") == "nosniff"
        assert response.headers.get("Cache-Control") == "no-store"
    bootstrap = endpoint.removesuffix("/mcp") + "/connect.codex"
    with urllib.request.urlopen(bootstrap, timeout=15) as response:
        instructions = response.read().decode()
        assert "list_skills" in instructions and "get_skill" in instructions
        assert "Never ask me to" in instructions
        assert "help" in instructions
    try:
        urllib.request.urlopen(endpoint, timeout=15)
    except urllib.error.HTTPError as error:
        if error.code != 401:
            raise
    else:
        raise RuntimeError("Unauthenticated MCP request was accepted")
    print("Public HTTPS health and rejection of unauthenticated MCP requests passed")


if __name__ == "__main__":
    main()
