# Maintainer Development

This guide is for repository maintainers. End users interact only through the MCP server and do not clone, publish from, or install files from this repository.

Canonical skill source lives on `main`; generated packages and the server catalogue are published from `release`. GitHub Actions owns manifests, versions and immutable skill tags.

Use Python 3.14, Node.js 24 and Terraform 1.17.2.

```sh
make setup
make check
make server-check
make infra-check
```

Create or edit canonical source under `plugins/<name>/skills/<name>/`. Each change set updates one skill. Use `make new-skill NAME=<name>` to scaffold a new skill and complete its instructions and metadata before validation. Use Conventional Commits with the skill identifier as scope.

`make dependency-lock` rebuilds both Python lock files after an input requirement changes. `make coverage-report` exports the tested coverage for SonarQube Cloud. `make security` runs dependency audits and the secret scan. `make workflow-lint` validates workflow syntax.

Read [release workflow](WORKFLOW.md), [AWS hosting](AWS-HOSTING.md) and [service security](SECURITY.md) before changing those areas. The user-facing README contains only the connection entry point and a paste-ready chat prompt.
