# Duplicate OAuth resource binding

The documented explicit oauth_resource setting combines with protected-resource discovery in the real Codex client. The authorisation request then contains the same resource parameter twice. Cognito rejects it with invalid_target and multi-resource binding is not supported.

Keep the exact registered callback, public client ID and fixed listener port. Let discovery supply the single resource indicator. No identity-provider permissions or scopes need to change.
