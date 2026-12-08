# Maintainer Development

End users interact through the MCP server. They do not clone this repository or install skill files. This guide covers the source, checks and deployment used by maintainers.

Use the Rust toolchain in `rust-toolchain.toml`, Python 3.14, Node.js 24 and Terraform 1.17.2. Rust runs the service. Python and Node.js remain build and release tools.

```sh
make setup
make check
make infra-check
make workflow-lint
```

`make server-check` runs formatting, Clippy with warnings treated as errors, real MCP client tests and measured Rust coverage. `make check` also runs the Python release tests, dependency audits, secret detection, Markdown checks and a real isolated plugin installation. Tests never change installed user plugins.

`make server-package` builds a static ARM64 Linux binary with the pinned Cargo lock file and Zig toolchain, then packages only the executable and generated catalogue. The connection instructions are embedded from `connect.codex`. No Python interpreter, package installer or compiler is part of the service artifact.

`make infra-check` generates a temporary catalogue and validates Terraform with separate validation metadata. It does not read or create authoritative hosting state. Hosting plans and applies use the existing encrypted S3 backend through GitHub Actions. The local managed network rejects Terraform's signed ranged reads of that backend.

Create canonical skills under `plugins/<name>/skills/<name>/`. Each change set updates one skill. Use `make new-skill NAME=<name>` and complete its instructions and metadata. Use a Conventional Commit scoped to the skill identifier. CI owns generated manifests, versions, release entries and immutable tags.

`make dependency-lock` rebuilds the Python CI lock file. Cargo dependencies use `Cargo.lock`; update that lock with Cargo and review the resulting dependency changes. `make coverage-report` exports measured Python coverage alongside Rust LCOV. Sonar imports both reports and the Clippy report. CodeQL checks Rust, Python and Actions. Dependabot covers Cargo, pip, npm and Actions.

Read [the release workflow](WORKFLOW.md), [AWS hosting](AWS-HOSTING.md), [service security](SECURITY.md) and [MCP client setup](MCP-CLIENT.md) before changing those areas.
