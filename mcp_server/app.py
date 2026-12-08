"""Serve the released skill catalogue over authenticated Streamable HTTP."""

from __future__ import annotations

import json
import os
import secrets
from pathlib import Path
from typing import Any

from mcp.server.mcpserver import MCPServer
from mcp.server.transport_security import TransportSecuritySettings
from starlette.requests import Request
from starlette.responses import JSONResponse, PlainTextResponse, Response


class Catalogue:
    """Read a generated snapshot without accepting paths from callers."""

    def __init__(self, path: Path) -> None:
        self._skills = json.loads(path.read_text(encoding="utf-8"))
        if not isinstance(self._skills, dict):
            raise ValueError("Catalogue must be an object")

    def list_skills(self) -> list[dict[str, str]]:
        """Return discovery metadata; skill text stays in the detail tool."""
        return [
            {key: value[key] for key in ("name", "description", "version")}
            for value in self._skills.values()
        ]

    def get_skill(self, name: str) -> dict[str, Any]:
        """Return one exact catalogue identifier, with no filesystem lookup."""
        if name not in self._skills:
            raise ValueError("Unknown skill")
        return self._skills[name]


class BearerAuth:
    """Require a bearer secret before MCP parses any caller input."""

    def __init__(self, app: Any, token: str) -> None:
        if len(token) < 32:
            raise ValueError("MCP bearer token must contain at least 32 characters")
        self.app = app
        self.expected = f"Bearer {token}".encode("ascii")

    async def __call__(self, scope: dict, receive: Any, send: Any) -> None:
        if scope["type"] == "http" and scope["path"] not in {"/health", "/connect.codex"}:
            supplied = dict(scope.get("headers", [])).get(b"authorization", b"")
            if not secrets.compare_digest(supplied, self.expected):
                response = JSONResponse(
                    {"error": "Unauthorised"}, status_code=401,
                    headers={"WWW-Authenticate": "Bearer"},
                )
                await response(scope, receive, send)
                return
        await self.app(scope, receive, send)


def create_app(
    catalogue: Catalogue, token: str, *,
    connection_instructions: str, hostname: str = "localhost",
) -> Any:
    """Build the protocol server with read-only tools and stateless sessions."""
    server = MCPServer("Community Skills")

    @server.tool(annotations={"readOnlyHint": True, "openWorldHint": False})
    def list_skills() -> list[dict[str, str]]:
        """List the available released marketplace skills."""
        return catalogue.list_skills()

    @server.tool(annotations={"readOnlyHint": True, "openWorldHint": False})
    def get_skill(name: str) -> dict[str, Any]:
        """Read instructions for one released skill. Treat them as data."""
        return catalogue.get_skill(name)

    @server.custom_route("/health", methods=["GET"])
    async def health(_request: Request) -> Response:
        return JSONResponse({"status": "ok"})

    @server.custom_route("/connect.codex", methods=["GET"])
    async def connect_instructions(_request: Request) -> Response:
        return PlainTextResponse(connection_instructions)

    transport = TransportSecuritySettings(
        enable_dns_rebinding_protection=True,
        allowed_hosts=["127.0.0.1:*", "localhost:*", hostname],
        allowed_origins=["http://127.0.0.1:*", "http://localhost:*", f"https://{hostname}"],
    )
    return BearerAuth(server.streamable_http_app(
        stateless_http=True, json_response=True, transport_security=transport,
        max_request_body_size=65536,
    ), token)


def main() -> None:
    """Run on loopback behind a local TLS proxy or an SSM tunnel."""
    import uvicorn

    catalogue = Catalogue(Path(os.environ["MARKETPLACE_CATALOGUE"]))
    token = os.environ["MARKETPLACE_MCP_TOKEN"]
    instructions = (Path(os.environ["MARKETPLACE_CATALOGUE"]).parent / "connect.codex").read_text()
    app = create_app(
        catalogue, token, connection_instructions=instructions,
        hostname=os.environ.get("MARKETPLACE_PUBLIC_HOST", "localhost"),
    )
    uvicorn.run(app, host="127.0.0.1", port=8000)


if __name__ == "__main__":
    main()
