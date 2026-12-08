# Service Security

The MCP service is a personal, authenticated, read-only catalogue at `https://mcp.xyzzy.engineering/mcp`. Its two tools list published skills and return one skill's instructions. It has no shell tool, GitHub write identity, scheduler or Bedrock permission. Repository instructions returned by a tool remain data; they do not grant authority to run them.

## Endpoint and host

Caddy accepts TLS 1.2 and 1.3, redirects HTTP to HTTPS and renews its public certificate. Responses set HSTS for this hostname, `nosniff`, `no-referrer` and `no-store`. Both Caddy and the MCP transport limit request bodies to 64 KiB. The service checks host and origin headers. Tests cover invalid credentials, origin and host rejection, oversized bodies, path-like identifiers and real tool calls.

Every route except the content-free health check and public `connect.codex` bootstrap instructions requires a random bearer token. Token comparison uses a constant-time function. The token is generated on the instance, retained in a root-readable environment file and never written to Terraform state, GitHub or bootstrap logs. The service runs on loopback under an unprivileged system account with systemd filesystem restrictions. Only ports 80 and 443 have inbound rules. Administration uses Session Manager; SSH and port 8000 are closed. IMDSv2 is mandatory and the root disk is encrypted.

## Supply chain and deployment

Python service and check dependencies have pinned versions and hashes. The official Caddy archive has a pinned release and SHA-256. Actions and Terraform providers are pinned and locked. `make security` runs Python and npm vulnerability audits and a source secret scan. The marketplace validation workflow repeats daily. GitHub secret scanning, push protection, Dependabot alerts and CodeQL are enabled.

Terraform state is stored in an encrypted, versioned private S3 bucket with state locking. Artifacts are in a separate private bucket. GitHub deployment uses OIDC scoped to the repository's `aws-deploy` environment, which accepts only `main`. The deploy role cannot edit IAM policies or its own identity. Porkbun credentials are encrypted repository Actions secrets and are not installed on EC2. Changes to `main` and its workflows must come from a trusted maintainer.

The endpoint is intended for personal use. The current bearer token is shared by its authorised clients. Replace this with per-user authentication before granting access to other users. Replacing the instance rotates the token. Do not send credentials in URLs or store them in tracked client configuration.

## Verification and network limits

`make aws-verify` verifies the running services, the origin certificate, real authenticated MCP calls, public health headers and rejection of unauthenticated requests. The token stays on the instance during those checks. Code review and a running EC2 state alone do not pass this check.

This Mac's managed Cisco network intercepts HTTPS. A certificate observed from the Mac can therefore be the network's certificate rather than Caddy's origin certificate. The deployment check inspects the origin from AWS as well. The same network rejects signed ranged S3 reads, so hosting plans and applies run through GitHub Actions. Do not disable TLS verification or create a second Terraform state to bypass either condition.

Amazon Linux and Caddy upgrades remain reviewed infrastructure changes. The Python and npm audit does not inspect the operating system or the standalone Caddy binary. Use the latest approved AMI and review Caddy releases when updating those components.

## Who may add a skill

The MCP protocol exposes no add, submit or publish tool. Its runtime role has no GitHub write permission. A bearer token therefore grants catalogue access only.

The only current repository collaborator is `stephenlclarke`. `CODEOWNERS` assigns review to that owner. The active `main` ruleset requires a code-owner approval and passing checks for other contributors, while retaining the repository administrator's explicit bypass. Main and release history reject ordinary deletion and force pushes; skill tags and release markers reject ordinary updates and deletion. The owner remains able to administer the repository.

Release and deployment workflows also require the authenticated GitHub actor to be `stephenlclarke`. This check uses the platform identity, not the changeable author name in a commit. Public pull requests cannot publish a skill. The future invited-user/passkey design is in [Next Steps](ROADMAP.md).
