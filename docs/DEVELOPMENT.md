# Maintainer development

End users interact through MCP. This guide covers repository maintenance only.

Use the pinned Rust toolchain, Node.js 24 and Terraform 1.17.2. All repository-owned service, validation, release, cost and deployment tooling is Rust. Node runs the Markdown linter and the isolated native package check. No Python interpreter or Python package environment is required.

```sh
make ci-deps
make check
make infra-check
make workflow-lint
```

`tools/maintainer` contains the owner CLI behind Make. `make check` runs workspace tests, Clippy, measured coverage, source and licence checks, dependency audits, two Rust secret checks, Markdown lint and an isolated installation of the generated candidate. This test never changes the user's installed plugins. There is no installed-plugin migration or synchronisation feature.

The payload checker parses supported scripts without executing contributor code. Python payload syntax is checked by the pinned native Rust Ruff binary; Python is not installed. Bash/sh, JavaScript and PowerShell use their syntax parsers. Unsupported executable formats, unsafe shebangs, links, development caches and excessive file sizes fail validation.

Canonical skills remain under `plugins/<name>/skills/<name>/`. `make new-skill` creates a maintainer scaffold. Complete its instructions, metadata, icon and full explicit licence before checks. Use one skill per PR and a Conventional Commit scoped to its name. CI owns generated manifests, versions, release entries and immutable tags.

`make server-package` produces an ARM64 Linux bootstrap executable and catalogue for Lambda. Connection instructions are embedded from `connect.codex`. The package contains no interpreter, compiler or package manager. Zig, Ruff and Infracost downloads use pinned official release checksums; Cargo tools and dependencies use pinned versions and lock files.

`make infra-check` uses separate validation metadata and does not modify hosting state. Authoritative hosting plans and applies run through GitHub Actions against the existing encrypted S3 backend. The prototype needs no backward compatibility. Its resources and package are retained until the replacement passes live verification.

`make dependency-lock` regenerates Cargo's lock file. Review dependency updates and run the audits. `make coverage-report` checks that measured workspace LCOV exists; Sonar imports LCOV and Clippy results. CodeQL checks Rust and Actions. Dependabot covers Cargo, npm and Actions.

See [the workflow](WORKFLOW.md), [hosting](AWS-HOSTING.md), [security](SECURITY.md), [cost checks](COSTS.md) and [client setup](MCP-CLIENT.md).
