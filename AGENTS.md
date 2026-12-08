# Personal Marketplace

Keep this repository independent of any employer. Use `main` for canonical source and `release` for generated, installable packages. Read `docs/WORKFLOW.md` before changing releases.

Contributor skill source belongs in `plugins/<name>/skills/<name>/`. Keep one skill per pull request. Generated manifests, marketplace entries, versions and immutable tags belong to CI. Never hand-edit generated release files on `main`.

Run `make check` before submission. This includes isolated real installation with the pinned CLI. Run `make server-check` for MCP changes and `make infra-check` for infrastructure changes. Preserve unrelated work and never change installed user plugins during tests.

The MCP service starts with read-only catalogue tools. Do not add GitHub write access, scheduled execution or model calls without an explicit request and tests for the new authority boundary. AWS deployments must verify the target account and free-plan eligibility. A free-tier label does not prove a zero running cost.

All end-user marketplace interaction must go through the MCP server. Keep the README to its branded header, connection instructions and paste-ready chat prompt. Put project and maintainer documents in `docs/`. Do not provide Git, repository-clone or local skill-installation fallbacks to users. Scheduled task execution and Bedrock are out of scope.
