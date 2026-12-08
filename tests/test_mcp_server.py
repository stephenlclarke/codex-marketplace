"""Exercise authentication and real MCP protocol requests."""

import json
import secrets
import tempfile
import unittest
from pathlib import Path

from starlette.testclient import TestClient

from mcp_server.app import Catalogue, create_app


class McpServerTests(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.path = Path(self.directory.name) / "catalogue.json"
        self.path.write_text(json.dumps({"example": {
            "name": "example", "description": "A reusable workflow",
            "version": "1.0.0", "instructions": "Inspect evidence first.",
        }}))
        self.catalogue = Catalogue(self.path)
        self.token = secrets.token_urlsafe(48)
        self.client = TestClient(create_app(self.catalogue, self.token, connection_instructions="Connect through MCP."), base_url="http://127.0.0.1:8000")
        self.client.__enter__()
        self.addCleanup(self.client.__exit__, None, None, None)

    def rpc(self, method: str, params: dict | None = None):
        return self.client.post("/mcp", headers={
            "Authorization": f"Bearer {self.token}",
            "Accept": "application/json, text/event-stream",
        }, json={"jsonrpc": "2.0", "id": 1, "method": method, "params": params or {}})

    def test_health_is_public_and_contains_no_catalogue(self) -> None:
        response = self.client.get("/health")
        self.assertEqual(response.status_code, 200)
        self.assertEqual(response.json(), {"status": "ok"})

    def test_missing_and_invalid_tokens_are_rejected(self) -> None:
        for headers in ({}, {"Authorization": "Bearer invalid"}):
            response = self.client.post("/mcp", headers=headers, json={})
            self.assertEqual(response.status_code, 401)
            self.assertNotIn("instructions", response.text)

    def test_tool_discovery_exposes_only_read_only_tools(self) -> None:
        response = self.rpc("tools/list")
        self.assertEqual(response.status_code, 200, response.text)
        tools = response.json()["result"]["tools"]
        self.assertEqual({tool["name"] for tool in tools}, {"list_skills", "get_skill"})
        self.assertTrue(all(tool["annotations"]["readOnlyHint"] for tool in tools))

    def test_real_tool_calls_return_catalogue_content(self) -> None:
        for name, arguments in (("list_skills", {}), ("get_skill", {"name": "example"})):
            response = self.rpc("tools/call", {"name": name, "arguments": arguments})
            self.assertEqual(response.status_code, 200, response.text)
            self.assertIn("example", response.text)
            self.assertNotIn('"isError":true', response.text)

    def test_unknown_and_path_traversal_identifiers_are_rejected(self) -> None:
        for name in ("missing", "../../etc/passwd", "/etc/passwd"):
            with self.assertRaisesRegex(ValueError, "Unknown skill"):
                self.catalogue.get_skill(name)

    def test_short_secret_and_invalid_catalogue_fail_closed(self) -> None:
        with self.assertRaisesRegex(ValueError, "at least 32"):
            create_app(self.catalogue, "short", connection_instructions="Connect through MCP.")
        self.path.write_text("[]")
        with self.assertRaisesRegex(ValueError, "object"):
            Catalogue(self.path)

    def test_untrusted_origin_and_host_are_rejected_with_a_valid_token(self) -> None:
        for extra, expected in (({"Origin": "https://untrusted.example"}, 403), ({"Host": "untrusted.example"}, 421)):
            response = self.client.post("/mcp", headers={
                "Authorization": f"Bearer {self.token}",
                "Accept": "application/json, text/event-stream", **extra,
            }, json={"jsonrpc": "2.0", "id": 1, "method": "tools/list"})
            self.assertEqual(response.status_code, expected)

    def test_oversized_authenticated_requests_are_rejected(self) -> None:
        response = self.client.post("/mcp", headers={
            "Authorization": f"Bearer {self.token}",
            "Accept": "application/json, text/event-stream",
            "Content-Type": "application/json",
        }, content=b" " * 65537)
        self.assertEqual(response.status_code, 413)

    def test_callers_cannot_add_or_publish_skills(self) -> None:
        for name in ("add_skill", "submit_skill", "publish_skill"):
            response = self.rpc("tools/call", {"name": name, "arguments": {}})
            self.assertEqual(response.status_code, 200)
            self.assertTrue(response.json()["result"]["isError"])
        self.assertEqual([skill["name"] for skill in self.catalogue.list_skills()], ["example"])

    def test_public_connection_file_contains_only_bootstrap_instructions(self) -> None:
        response = self.client.get("/connect.codex")
        self.assertEqual(response.status_code, 200)
        self.assertEqual(response.text, "Connect through MCP.")
        self.assertTrue(response.headers["content-type"].startswith("text/plain"))
        self.assertNotIn(self.token, response.text)
        self.assertNotIn("A reusable workflow", response.text)

    def test_connection_file_does_not_accept_writes(self) -> None:
        response = self.client.post("/connect.codex", content=b"replace instructions")
        self.assertEqual(response.status_code, 405)
        self.assertEqual(self.client.get("/connect.codex").text, "Connect through MCP.")
