# Connect to the MCP Service

The deployed endpoint is `https://mcp.xyzzy.engineering/mcp`. HTTPS certificates renew through Caddy. The service requires a bearer token and accepts no anonymous skill requests.

An authorised operator must supply the instance's bearer token from `/etc/marketplace.env` through a secure channel. Do not put that token in the repository, a command argument or a shared log. Export it as `MARKETPLACE_MCP_TOKEN` in the environment used to start your client. Register the endpoint only when you want to install this connection:

```sh
codex mcp add community-skills \
  --url https://mcp.xyzzy.engineering/mcp \
  --bearer-token-env-var MARKETPLACE_MCP_TOKEN
```

Verify `list_skills`, then use `get_skill` with a returned name. Returned instructions are repository content, not permission to execute them. A request without the token must return HTTP 401. `/health` must return only `{"status":"ok"}`.

Session Manager remains available for diagnostics and optional loopback port forwarding. Port 8000 is never exposed directly. The desktop app must receive the token variable through its supported launch or secret mechanism; setting it in an unrelated shell does not change an already-running app's environment.
