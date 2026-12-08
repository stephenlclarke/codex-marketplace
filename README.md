# Community Skills Marketplace

A public, personal marketplace for reusable AWS and general-purpose workflows. Source lives on `main`. GitHub Actions generates installable plugins on `release`, with a separate immutable tag for each skill version.

## Use a published skill

```sh
codex plugin marketplace add https://github.com/stephenlclarke/codex-marketplace.git --ref release
codex plugin add publish-skill@codex-marketplace
```

Install only the requested skill. The repository also includes a synchroniser that checks selected and already-installed plugins before changing them.

## Contribute

Use Python 3.14 and Node.js 24 or newer.

```sh
make setup
make new-skill NAME=my-skill
make check
```

Complete the generated skill before opening a pull request. Each pull request changes one skill. Use `feat(my-skill): ...`, `fix(my-skill): ...` or a breaking-change marker. CI owns manifests, catalogue entries, versions and tags.

## Hosted MCP service

The Python MCP service exposes `list_skills` and `get_skill` over authenticated Streamable HTTP at `/mcp`. It reads a generated catalogue and has no GitHub write access, model access or scheduler. Its public health route returns no skill content.

AWS infrastructure uses one `t4g.micro`, an encrypted 8 GiB disk, a private S3 artifact bucket and Session Manager. It creates no load balancer or NAT gateway. Terraform manages the Porkbun DNS record for `mcp.xyzzy.engineering`, its stable public address and HTTPS access. See [client setup](docs/MCP-CLIENT.md) and [AWS hosting](docs/AWS-HOSTING.md) for account details, deployment and cost limits.

## Checks and operations

- `make check`: source policy, unit tests, coverage, secret scan, candidate generation and real isolated plugin installation.
- `make server-setup server-check`: install locked service dependencies and test HTTP authentication and MCP tools.
- `make catalogue`: export a strictly validated release snapshot for hosting.
- `make infra-check`: Terraform formatting and configuration validation.
- `make aws-deploy aws-verify`: deploy the published snapshot with Terraform, then check HTTPS, authentication and real tools.
- [Release workflow](docs/WORKFLOW.md): publishing, retirement and rollback.
- [Next steps](docs/ROADMAP.md): GitHub submissions and scheduled Bedrock jobs.

See [service security](docs/SECURITY.md) for the authentication boundary, deployment controls and live checks.
