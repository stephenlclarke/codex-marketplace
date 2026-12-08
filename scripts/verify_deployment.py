"""Verify public HTTPS and authenticated MCP tools without exporting the token."""

from __future__ import annotations

import json
import subprocess
import time
import urllib.error
import urllib.request


REMOTE_CHECK = r'''set -eu
cloud-init status --wait
systemctl is-active marketplace caddy
python3.12 - <<'PY'
import json
from pathlib import Path
import socket
import ssl
import time
import urllib.request

env = dict(line.split('=', 1) for line in Path('/etc/marketplace.env').read_text().splitlines())
hostname = env['MARKETPLACE_PUBLIC_HOST']
url = 'https://' + hostname + '/mcp'
# Caddy starts before initial certificate issuance has finished.
certificate_deadline = time.monotonic() + 180
while True:
    try:
        with socket.create_connection((hostname, 443), timeout=15) as connection:
            with ssl.create_default_context().wrap_socket(connection, server_hostname=hostname) as tls:
                certificate = tls.getpeercert()
                print(json.dumps({'tls': tls.version(), 'issuer': certificate['issuer'],
                                  'expires': certificate['notAfter']}))
        break
    except (OSError, ssl.SSLError):
        if time.monotonic() >= certificate_deadline:
            raise
        time.sleep(5)
headers = {'Authorization': 'Bearer ' + env['MARKETPLACE_MCP_TOKEN'],
           'Content-Type': 'application/json',
           'Accept': 'application/json, text/event-stream'}
def call(method, params):
    body = json.dumps({'jsonrpc': '2.0', 'id': 1, 'method': method, 'params': params}).encode()
    request = urllib.request.Request(url, data=body, headers=headers)
    with urllib.request.urlopen(request, timeout=30) as response:
        result = json.load(response)
    assert 'error' not in result, 'MCP protocol error'
    return result['result']
tools = call('tools/list', {})['tools']
assert {tool['name'] for tool in tools} == {'list_skills', 'get_skill'}
assert all(tool['annotations']['readOnlyHint'] for tool in tools)
listing = call('tools/call', {'name': 'list_skills', 'arguments': {}})
assert not listing.get('isError'), 'Catalogue tool failed'
result = call('tools/call', {'name': 'get_skill', 'arguments': {'name': 'publish-skill'}})
assert not result.get('isError'), 'Skill detail tool failed'
print('Authenticated HTTPS: tool discovery, catalogue and skill retrieval passed')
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
        "--parameters", json.dumps({"commands": [REMOTE_CHECK], "executionTimeout": ["900"]}),
        "--output", "json",
    ))["Command"]["CommandId"]
    deadline = time.monotonic() + 960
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
