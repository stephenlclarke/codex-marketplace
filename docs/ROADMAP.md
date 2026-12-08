# Next Steps

The earlier design discussion proposed server-side GitHub submission, followed by scheduled Bedrock work. This repository first establishes the generic marketplace and read-only hosted catalogue. The following are separate changes, not implemented capabilities.

## GitHub submissions

Add an authenticated submission tool backed by a GitHub App limited to this repository. Accept only canonical skill files. Validate paths, payloads and release intent before creating a branch and pull request. Reject generated manifests, workflow edits, arbitrary repository names and commands. Keep merge and release authority outside this service. Test retries so a repeated request updates one submission rather than creating duplicates.

## Scheduled Bedrock work

Run only explicitly approved jobs with pinned instructions, a model allowlist, tool permissions, time limits and recorded outputs. An instance timer is possible for a small pilot. A managed scheduler and isolated worker would give stronger failure isolation if later justified by cost and scale.

Enforce the per-job token allowance before every model call, including retries. Count the complete input, reserve input plus allowed output atomically against a persisted run ID, and reject calls that cannot fit. Reconcile reported usage after success. Retain reservations when usage is unknown. Duplicate scheduled deliveries must share the same allowance. Bedrock `maxTokens` limits output for one request; it is not a total job cap. AWS Budgets is an alert, not an inference kill switch.

Test that an exhausted allowance results in zero further model calls. Account for cached and reasoning tokens for each allowed model before describing the allowance as a hard cap. No Bedrock or scheduler permissions are granted by the current instance role.

## Passkeys and permission to submit

For the future submission tool, use invite-only Cognito Essentials managed login with passkeys, user verification required, and MCP OAuth authorisation-code flow with PKCE. No Cognito user pool or passkey flow is deployed yet. Check the client-registration and resource-binding flow with each supported MCP client before enabling writes.

The server must validate token signature, issuer, expiry and audience for this MCP endpoint. It must then check a server-managed permission for the user's stable identity. A valid login or a requested OAuth scope alone does not grant submission rights. Default to no write access. Use separate reader, submitter and owner roles. Only the owner can approve submitters; public account creation must stay disabled.

Authorised submitters may create reviewed skill proposals. The service validates the exact skill payload, records the submitting identity and content digest, and opens a pull request. It cannot merge or publish directly. Permission removal must block subsequent write requests, including requests made with an otherwise valid unexpired token. Recovery and initial passkey enrolment must not provide an unreviewed route into the submitter role.

Scheduled jobs require their own limited service identity and explicit submission permission. They must not store or reuse a person's passkey. The existing shared bearer token remains read-only and must never become a credential for submission.

Cognito Essentials currently includes a free tier for the first 10,000 direct/social monthly active users. This is separate from the account's six-month AWS Free plan. Confirm service availability, client compatibility and other service charges before provisioning. [Cognito passkeys](https://docs.aws.amazon.com/cognito/latest/developerguide/authentication.html), [Cognito pricing](https://aws.amazon.com/cognito/pricing/) and [MCP authorisation](https://modelcontextprotocol.io/specification/latest/basic/authorization).
