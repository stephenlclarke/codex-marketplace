# Next Steps

The earlier design discussion proposed server-side GitHub submission, followed by scheduled Bedrock work. This repository first establishes the generic marketplace and read-only hosted catalogue. The following are separate changes, not implemented capabilities.

## GitHub submissions

Add an authenticated submission tool backed by a GitHub App limited to this repository. Accept only canonical skill files. Validate paths, payloads and release intent before creating a branch and pull request. Reject generated manifests, workflow edits, arbitrary repository names and commands. Keep merge and release authority outside this service. Test retries so a repeated request updates one submission rather than creating duplicates.

## Scheduled Bedrock work

Run only explicitly approved jobs with pinned instructions, a model allowlist, tool permissions, time limits and recorded outputs. An instance timer is possible for a small pilot. A managed scheduler and isolated worker would give stronger failure isolation if later justified by cost and scale.

Enforce the per-job token allowance before every model call, including retries. Count the complete input, reserve input plus allowed output atomically against a persisted run ID, and reject calls that cannot fit. Reconcile reported usage after success. Retain reservations when usage is unknown. Duplicate scheduled deliveries must share the same allowance. Bedrock `maxTokens` limits output for one request; it is not a total job cap. AWS Budgets is an alert, not an inference kill switch.

Test that an exhausted allowance results in zero further model calls. Account for cached and reasoning tokens for each allowed model before describing the allowance as a hard cap. No Bedrock or scheduler permissions are granted by the current instance role.
