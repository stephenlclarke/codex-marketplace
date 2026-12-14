# Service Security

The service is a stateless Rust MCP catalogue with three read tools (`help`, `list_skills`, `get_skill`) and a separately authorised proposal tool (`submit_skill`). It has no shell, scheduler or Bedrock permission. Skill lookup uses an immutable in-memory map and never converts a caller's identifier into a path or URL. The project's Rust source forbids unsafe code.

## Identity and permission

Cognito Essentials provides individual browser sign-in and WebAuthn passkeys with device user verification required. Only the owner can create accounts and assign the `marketplace-readers` group. Email OTP supports initial enrolment and recovery. The pool does not accept public sign-up. Passkey sign-in is preferred; it is not a claim that email recovery has the same phishing resistance.

OAuth uses authorization-code flow with PKCE and exact registered callbacks. The service accepts only RS256 access tokens with a valid Cognito signature, the configured issuer, this MCP resource as audience, an approved client ID, the read scope, an authorised reader group and a valid lifetime. ID tokens, other audiences, other clients and unsigned or altered tokens are rejected. No shared-token fallback remains.

Access tokens last five minutes; refresh tokens last one day. A revoked user can retain access with an existing token until its expiry plus up to 30 seconds of clock allowance. The signing-key client uses verified HTTPS, disables redirects, limits response size and refreshes the trusted key cache every five minutes. An unavailable or stale key cache fails closed. Unrecognised key IDs do not cause a network fetch per request.

## Audit trail

The Rust service records JSON audit events for HTTP requests, authenticated protocol requests and tool outcomes. Events include time, a server-generated request ID, verified user subject and username, OAuth client ID, source IP, route, operation, status and duration. Rejected callers have no asserted identity. Forwarded usernames and unverified JWT claims are never used as proof of identity.

Credentials, cookies, query strings, request arguments, skill instructions and returned skill text are not logged. API Gateway records transport outcomes separately. The Lambda adapter accepts only the configured API/account context and a valid private origin value. It derives the request ID from the gateway context and ignores caller-supplied identities. The verified API Gateway HTTP context supplies the client address for both audit events and the application IP limit. Caller-supplied forwarding headers never select that address.

A request is accepted only after its initial audit event can be written; failure returns a retry response. Lambda delivers application output to a private CloudWatch group with 90-day retention. The runtime can append but cannot delete that group or change its retention. API Gateway and edge logs provide separate boundary evidence. The audit trail depends on AWS delivery and is an operational record, not a guarantee of lossless compliance archiving.

## Edge and resource protection

CloudFront fronts the public hostname, with AWS WAF IP rate limiting and reputation protection. HTTPS connects it to API Gateway's regional custom domain. The default execute-api endpoint is disabled. The Lambda adapter requires the random private origin value before processing a request. API Gateway validates JWTs on `/mcp`; the service separately applies its full reader and submitter checks. The stack has no public EC2 instance, SSH port or host administration channel.

CloudFront and WAF use standard usage-based pricing. AWS Free account plans cannot use CloudFront flat-rate subscriptions, including the plan named Free. Deployment cannot create or approve a pricing-plan subscription or upgrade the AWS account. CloudFront provides always-on DDoS protection; WAF rate and request rules add controls, without a guarantee against every attack. WAF logs and sampled data substitute credentials and request bodies. CloudFront standard logging v2 records only selected connection and outcome fields. Neither edge log includes request paths or query values. Both private CloudWatch groups retain records for 90 days. [AWS account-plan restrictions](https://docs.aws.amazon.com/PricingPlanManager/latest/UserGuide/plans.html).

WAF limits each source IP to 1,200 requests per five minutes. API Gateway also enforces a service-wide five requests per second with a burst of ten. Within each warm runtime, the application limits an IP to 600 requests per minute, a verified user to 120 per minute, concurrent requests to 16 and request bodies to 3 MiB to support bounded image uploads. Submissions have a separate three-per-minute user limit and one active proposal writer per runtime. Limiter storage is bounded. Overload returns a retry response. Request reads and handlers have time limits. These limits protect availability and do not replace edge protection.

## Transport and host

CloudFront and API Gateway use modern TLS policies. HSTS, `nosniff`, `no-referrer`, `no-store` and the MCP resource challenge apply at the edge, including authentication errors. The ARM64 Lambda package contains the Rust executable and validated catalogue. It has no compiler, interpreter or package manager. Lambda owns the underlying host. Background key refresh is also checked before warm invocations because the execution environment can freeze between requests.

## Supply chain and deployment

Cargo dependencies are locked and audited. Clippy treats warnings as errors; the protocol, identity, audit-redaction and resource-limit tests run in CI. Maintainer tooling is Rust. Node.js supports repository formatting and the isolated package check. Dependencies are locked and audited. CodeQL checks Rust and Actions; Sonar imports measured workspace Rust coverage and Clippy results. Actions and Terraform providers are pinned. Secret scanning and push protection are enabled.

Terraform state and service artifacts use separate encrypted private S3 buckets with HTTPS-only access and access logging. The private origin header is stored in that protected state and the Lambda configuration. User credentials and OAuth refresh tokens are not stored there. Porkbun credentials and the owner email are protected GitHub deployment secrets, not supplied to the runtime.

Publishing and deployment require the immutable owner actor ID and protected `main` environments. GitHub OIDC trust includes the immutable repository ID. The deployment role manages the named runtime role and the application's infrastructure, but cannot edit its own IAM identity or policies. Anyone allowed to change trusted deployment source must be trusted with that authority. The runtime appends audit records. Submission permission optionally adds access to its one App SecureString parameter. App credentials are fetched with execution-role credentials directly into memory, outside Terraform state.

The public GitHub repository contains the published skill text. Authentication controls this service's access and audit trail; it does not make public source confidential or revoke text a client already holds.

## Submission boundary

The server checks the current submitter allowlist on protected `main` on every submission. Removing a grant blocks subsequent writes even with an otherwise valid reader token. A reader cannot supply their identity or bypass the allowlist. The dedicated GitHub App requests only contents and PR write access for this repository. No owner PAT is installed. Branch protection must prevent the App from updating or merging `main` and must keep owner-only merge authority.

The tool accepts bounded fields and generates fixed paths under one validated skill name. It cannot edit workflows, generated manifests or arbitrary paths. It includes a full skill licence and optional separate icon terms. Explicit acknowledgements cover public content and contribution rights. Obvious credential patterns are rejected before Git writes; CI's independent secret scan and owner review remain necessary. Automated checks cannot prove that arbitrary text contains no personal or confidential information.

Image fetches use HTTPS on port 443, reject credentials and redirects, validate every resolved address and pin those addresses for the request. Local, private, link-local, metadata, multicast and special-purpose addresses are rejected. Images have bounded download size, dimensions and decode memory; supported raster formats are re-encoded as metadata-free PNG. The gallery inserts text as text and isolates image content; it has no direct network or credential access.

There is one shared marketplace backed by this public repository. Registration and submission instructions warn against personal details, credentials and confidential material. The platform uses Apache 2.0; separately submitted skills retain their explicitly supplied licences and notices.
