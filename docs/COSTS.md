# AWS cost checks

Infrastructure PRs get an Infracost cost report in a maintained PR comment and a GitHub file annotation. The workflow calls `make cost-pr`. It reads source, without Terraform state or AWS credentials. Estimates precede account credits and tax; unsupported resources and unmodelled traffic can add costs. A missing estimate never means zero cost.

The free allowance is limited to 1,000 runs per month. The workflow starts only for PRs that change `infra/**`, with no scheduled scans. Automatic credential-backed estimates require an owner-triggered, same-repository PR. Forks and untrusted actors receive no pricing credentials. The report is reused within the month when both base and head infrastructure trees are unchanged, so an unrelated source update does not spend another run.

After a successful deployment, `make cost-baseline` records the deployed baseline only if the saved Terraform plan contains actual managed-resource changes. No-op deployments do not use a pricing run. Deployment verification must also pass before the baseline job starts.

The dedicated, non-expiring CLI v2 token is named `xyzzy.engineering` in Infracost. Its Actions secret is `INFRACOST_CLI_AUTHENTICATION_TOKEN`. The owner keeps local copies under `~/.secrets`; no token belongs in this public repository. The personal MCP token is separate and is not used by CI.

The CLI version and official release archive checksums are pinned. It receives only its pricing token and selected CI metadata. Vendor diagnostics are captured to prevent accidental display of other credentials. GitHub comment updates use the job's separate, repository-scoped token. No AWS deployment identity is available to the pricing job.

Baseline uploads retain GitHub's branch name and ref type. The ref type is needed for Infracost to recognise the branch in a detached release checkout. Tests check this metadata boundary while ensuring AWS credentials and the GitHub token remain excluded.

Owner workflow permissions and normal branch protection control changes to this integration. Do not run credential-backed checks against untrusted workflow or helper changes. A failed pricing run fails its cost job; it does not invent a result.

References: [Infracost GitHub Actions integration](https://www.infracost.io/docs/integrations/github_actions/), [pricing and allowance](https://www.infracost.io/pricing), [AWS hosting estimate](AWS-HOSTING.md).
