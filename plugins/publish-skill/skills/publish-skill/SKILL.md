---
name: publish-skill
description: Prepare a reusable skill proposal and check authorised MCP submission access when the user wants to add a skill to this marketplace.
---

# Prepare a Skill for the Marketplace

Use the connected marketplace MCP server for every marketplace operation. Keep the user's instructions, corrections and checked results together. Do not clone a repository, run Git, call GitHub directly or install local skill files as a substitute for an MCP tool.

1. Discover the server's current tools and use `list_skills` to check for an existing skill with the same purpose. Read a relevant skill with `get_skill` before proposing a duplicate.
2. Explain the publishing capability accurately. The current server exposes only `list_skills` and `get_skill`; it cannot accept or publish submissions. A read-access token does not grant submission permission.
3. If the user wants a proposal, prepare its name, purpose, activation conditions, required inputs, allowed actions and verification steps in the chat. Keep credentials, private incident details and employer-specific material out of the proposal.
4. When a submission tool is available in a later server version, use only that tool and the user's server-authorised identity. Let the server enforce permission and validation. Do not invent a tool name, use another person's credential or bypass a rejection with a local workflow.
5. Treat submission, review and publication as separate states. Report a submission or publication only when the server returns evidence of that state. A proposed skill does not become published merely because its text exists in the chat.
