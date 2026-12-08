"""Check deployment verification without requiring live AWS credentials."""

import io
import json
from pathlib import Path
import sys
import unittest
import urllib.error
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))

import verify_deployment


class DeploymentVerificationTests(unittest.TestCase):
    def health_response(self):
        response = io.BytesIO(b'{"status":"ok"}')
        response.headers = {
            "Strict-Transport-Security": "max-age=31536000",
            "X-Content-Type-Options": "nosniff", "Cache-Control": "no-store",
        }
        return response

    def responses(self, status: str = "Success") -> list[str]:
        return [
            json.dumps({"instance_id": {"value": "i-example"}, "mcp_url": {"value": "https://mcp.example.test/mcp"}}),
            json.dumps({"InstanceInformationList": [{"PingStatus": "Online"}]}),
            json.dumps({"Command": {"CommandId": "example-command"}}),
            json.dumps({"Status": status, "StandardOutputContent": "Tools passed", "StandardErrorContent": "Service failed"}),
        ]

    def test_remote_check_is_valid_python_and_requires_oauth_and_audit(self) -> None:
        script = verify_deployment.REMOTE_CHECK.split("<<'PY'\n", 1)[1].rsplit("\nPY", 1)[0]
        compile(script, "remote-check", "exec")
        self.assertNotIn("print(env", script)
        self.assertIn("Invalid credential was accepted", script)
        self.assertIn("audit.jsonl", script)
        self.assertNotIn("MARKETPLACE_MCP_TOKEN", script)

    def test_success_checks_public_health_and_rejects_missing_auth(self) -> None:
        error = urllib.error.HTTPError("https://example.test/mcp", 401, "Unauthorised", {}, None)
        with (
            mock.patch.object(verify_deployment, "command", side_effect=self.responses()) as command,
            mock.patch.object(verify_deployment.urllib.request, "urlopen", side_effect=[self.health_response(), io.BytesIO(b"help list_skills get_skill Never ask me to"), error]),
        ):
            verify_deployment.main()
        self.assertIn("i-example", command.call_args_list[2].args)
        self.assertIn("example-command", command.call_args_list[3].args)

    def test_service_failure_stops_before_public_requests(self) -> None:
        with (
            mock.patch.object(verify_deployment, "command", side_effect=self.responses("Failed")),
            mock.patch.object(verify_deployment.urllib.request, "urlopen") as request,
        ):
            with self.assertRaisesRegex(RuntimeError, "Service check Failed"):
                verify_deployment.main()
        request.assert_not_called()

    def test_an_unauthenticated_success_is_a_failure(self) -> None:
        with (
            mock.patch.object(verify_deployment, "command", side_effect=self.responses()),
            mock.patch.object(verify_deployment.urllib.request, "urlopen", side_effect=[self.health_response(), io.BytesIO(b'help list_skills get_skill Never ask me to'), io.BytesIO(b'{}')]),
        ):
            with self.assertRaisesRegex(RuntimeError, "Unauthenticated"):
                verify_deployment.main()

    def test_non_authentication_http_failure_is_not_hidden(self) -> None:
        error = urllib.error.HTTPError("https://example.test/mcp", 502, "Bad gateway", {}, None)
        with (
            mock.patch.object(verify_deployment, "command", side_effect=self.responses()),
            mock.patch.object(verify_deployment.urllib.request, "urlopen", side_effect=[self.health_response(), io.BytesIO(b"help list_skills get_skill Never ask me to"), error]),
        ):
            with self.assertRaises(urllib.error.HTTPError):
                verify_deployment.main()

    def test_command_uses_argument_lists_and_propagates_failures(self) -> None:
        with mock.patch.object(verify_deployment.subprocess, "check_output", return_value=" result\n") as run:
            self.assertEqual(verify_deployment.command("terraform", "output"), "result")
        run.assert_called_once_with(("terraform", "output"), text=True)
