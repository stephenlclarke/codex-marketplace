# Marketplace qualification blockers

Codex appends a server-specific identifier to its OAuth callback because Cognito does not advertise issuer-bound authorisation responses. The existing callback allowlist contains only the older plain localhost callback. A new Codex connection therefore cannot complete its normal OAuth flow.

Register the exact callback for the public marketplace URL, use a fixed local listener port, and preserve the existing ChatGPT and development callbacks. No new client, user, scope or submission grant is needed.

A separate release test copies every real catalogue skill into one commit but then requires that commit to change only publish-skill. A candidate containing a second skill reproduces the failure: `Maintenance failed: Use one skill per commit`. Restrict the fixture to its named skill while retaining the one-skill rule.
