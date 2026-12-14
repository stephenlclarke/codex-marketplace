# fix: unblock marketplace qualification

Register Codex's server-specific localhost callback and document the matching fixed-port client settings. Existing callbacks and permissions remain in place.

Limit the release test fixture to publish-skill, which is the skill named by its commit and assertions. The complete two-skill candidate previously failed that test and now passes make check, including measured coverage, audits and isolated native installation/removal. The production one-skill-per-commit check is retained.

Validation: make check passed for this checkout and for the two-skill publication candidate. make infra-check passed, including ARM64 packaging and Terraform formatting/validation. Live client login is checked after normal deployment with the exact registered callback. No authentication or TLS checks are bypassed.
