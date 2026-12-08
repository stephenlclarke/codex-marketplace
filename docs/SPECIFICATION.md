# Shared Marketplace Specification

Updated 8 December 2026. This document records the requested implementation; deployment is complete only after the checks in the acceptance section pass against the published `main` commit.

## Scope

Run one shared marketplace from this one public repository. Personal marketplaces and private skill visibility are unsupported. Every registered reader can discover every published skill. Users interact through the authenticated MCP server, including an in-plugin gallery. Native plugin-directory cards are controlled by the client; registering an MCP connection does not automatically create a separate native plugin for each skill.

The service uses Rust and the official SDK's stateless Streamable HTTP transport. MCP uses dated protocol versions; there is no generic MCP protocol version named v2. Do not retain per-client protocol sessions or use sticky sessions. Persistent identity, audit records and GitHub PRs are independent of transport sessions.

## Registration and access

Keep individual, invite-only sign-in and passkey enrolment. Show the registration warning in the connection instructions and server help: this is a shared marketplace backed by a public repository; submitted skills, descriptions, icons and PR discussions are public; never submit personal details, credentials or confidential material. Platform licensing does not determine the licence of an independently submitted skill.

Reading and submitting are separate permissions. A valid reader login does not grant submission permission. The owner controls the server's submitter allowlist. Check current permission for each submission. Do not trust a user-supplied identity, role, repository, path or publishing decision. No public visitor may grant themselves access.

## Submission

Inspect supplied skill metadata before asking questions. Keep an existing description; otherwise the user's ChatGPT drafts a simple one-line description and asks for facts it cannot infer. Only shared visibility is supported. Stop if a user requests private storage rather than silently changing the choice.

Ask for an icon choice: a supplied HTTPS image URL, a supported chat attachment, an image created by the user's client, or a server default. Image generation is a client capability. Never claim an image was uploaded merely because it appears in chat. Default artwork uses varied monochrome shapes and colours. Validate and normalise uploaded images, bound memory and size, strip metadata, block internal-network fetches and disallow unsafe formats.

Preserve an existing skill licence, its full text and attribution notices. Otherwise ask the submitter to select a licence. Include an explicit licence identifier, full licence file and required notices in the PR; never silently apply the platform's Apache licence. Keep separate icon licensing where supplied. Show the description, shared visibility, icon and licence before confirmation. Require confirmation of publication rights and the public-content warning before opening a PR.

The server validates bounded canonical skill inputs, scans for credential material and creates one skill PR through a narrowly scoped GitHub App. It must not hold an owner PAT or offer arbitrary GitHub operations. Retries for the same confirmed content and user reuse the same proposal. The server cannot merge or publish. Do not log skill content, attachment URLs or credentials.

## Review and publication

Only the repository owner can merge changes to `main`. Require the owner's code-owner approval and passing checks for submission PRs. Public GitHub visitors may still post comments or reviews; those do not provide merge authority. The owner may squash their own implementation PR after checks pass.

On the owner's merge, the existing Makefile-driven GitHub workflow validates and generates the released marketplace, then deploys that published snapshot. A submission is pending until its PR is merged, publishing succeeds and a fresh server lookup confirms it. The gallery and lookup expose the skill's description, version, icon and licence.

## Licensing and exclusions

The platform code, infrastructure, CI/CD and project documentation use Apache 2.0. Independently submitted skills retain their explicit licences and notices. See `LICENSING.md`. Scheduled skill execution and Bedrock remain out of scope.

## Acceptance

Verify stateless requests using the real SDK client, with no retained session identifier. Prove unauthenticated and unauthorised submissions fail; missing description, icon choice, licence or confirmation requests the missing input without creating a PR. Prove inputs cannot write outside one canonical skill directory, fetch internal addresses, change identity, merge or publish. Test that the PR includes the licence and icon. Verify owner-only merge controls through GitHub and successful publication through a fresh authenticated catalogue lookup. Render the gallery and confirm all published skills appear, with their licences. Run Rust checks, dependency auditing, CodeQL, Sonar, repository checks and Terraform validation on the final source. Validate the deployed identity, origin restrictions, audit delivery and endpoint from the actual final `main` commit.
