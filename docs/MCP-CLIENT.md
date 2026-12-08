# User Access

All user interaction with the marketplace goes through `https://mcp.xyzzy.engineering/mcp` over Streamable HTTP. Users do not clone the repository, run Git, publish through GitHub or install skill files locally. The README is the connection entry point and contains a paste-ready chat prompt.

## Current connection

Access is invite-only. The service currently requires a bearer credential supplied through the client's supported secure credential input. Never put that credential in a chat, URL or tracked configuration. A local ChatGPT or Codex client must support remote MCP and the required authentication method. Connection settings and workspace permissions remain client responsibilities; a prompt cannot bypass them.

The verified tools are `list_skills` and `get_skill`. Both are read-only. The content-free `/health` endpoint and public `/connect.codex` instructions are bootstrap HTTP routes, not MCP tools. Add, update, delete and publish operations are not exposed. Do not describe a skill proposal as an accepted submission.

## Verify access

Select the server connection in the chat. Discover its tools and make a real `list_skills` call. Choose a returned identifier and call `get_skill`. Do not report a successful connection from the README or the public health response alone.

A missing or invalid bearer credential must receive HTTP 401. A read-only caller cannot create submission rights by requesting a scope or naming an unimplemented tool.

The planned invited-user/passkey flow is described in [the roadmap](ROADMAP.md). It is not enabled yet. Maintainer CLI diagnostics and deployment operations belong in [AWS hosting](AWS-HOSTING.md), not the user journey.

[Official ChatGPT connection guidance](https://help.openai.com/en/articles/12584461-connecting-custom-mcp-servers-in-chatgpt).
