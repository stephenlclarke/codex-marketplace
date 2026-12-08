# AWS hosting

Terraform deploys the stateless Rust MCP service on ARM64 Lambda behind API Gateway, CloudFront and WAF. The service hostname is `mcp.xyzzy.engineering`; Porkbun manages DNS. The target account is `426770175389`, with application resources in Stockholm (`eu-north-1`) and edge resources in `us-east-1`.

## Deployment

Only the owner can merge to `main`. The Make-driven publisher generates the checked release snapshot from that source. Its successful run triggers the protected AWS deployment workflow. That workflow builds the Rust bootstrap and catalogue, plans against the existing S3 backend, applies the saved plan, then verifies the actual Lambda code and HTTPS service. The old endpoint is disposable. Terraform forgets its exact resources without destroying them; the owner retires them only after Lambda code, HTTPS, authentication, origin controls and audit delivery are verified. Its package remains available until rollback cleanup.

The deployment uses a repository-bound GitHub OIDC identity. Its account check must pass. Keep the existing backend bucket, state key and private bootstrap state. Do not create an alternate hosting state to work around local network restrictions.

```sh
make ci-deps
make check
make infra-check
```

Authoritative hosting apply runs in GitHub Actions. Bootstrap permissions are owner-managed separately with `make bootstrap-plan` and `make bootstrap-apply`. Deployment cannot edit its own IAM identity, subscribe to CloudFront pricing plans or upgrade the AWS account plan.

## Transport and identity

CloudFront sends HTTPS to API Gateway's regional custom domain. A 48-character private origin value is checked in constant time before requests reach the application. API Gateway's default execute-api endpoint is disabled. A direct request to the custom origin fails the origin check. API Gateway also validates Cognito access tokens on `/mcp`; the Rust service separately checks issuer, resource audience, client, group, scope and expiry. Exact public routes provide health, connection instructions and OAuth discovery.

A CloudFront response policy supplies the MCP OAuth resource challenge even when API Gateway rejects a request before Lambda. It also applies HSTS, `nosniff`, `no-referrer` and `no-store`. Modern TLS policies protect viewer and origin connections. Each connection negotiates its own algorithms; no universal post-quantum claim is made.

Cognito provides invite-only individual sign-in and passkeys. Supply the owner email through the deployment environment's `OWNER_EMAIL` secret. Register each client's exact supported callback before connecting. Owner passkey enrolment and a real client OAuth call require user interaction; automated health checks do not establish a connected chat.

## Auditing and limits

Lambda sends structured application audit events to a private CloudWatch group with 90-day retention. API Gateway, redacted WAF logs and metadata-only CloudFront logging provide separate boundary records. Logs exclude credentials, request bodies, skill text and query values. A dashboard shows verified users, tools and rejected requests. There is no host log agent, local spool, SSH service or public EC2 address.

API Gateway limits the service to five requests per second with a burst of ten. WAF applies a per-IP five-minute rate limit and an IP reputation rule. The application adds bounded limits per warm runtime, including per-user submissions, body size and concurrent work. The account's observed Lambda concurrency quota was ten on 8 December 2026. Do not treat per-runtime counters as a distributed per-user quota or a complete DDoS guarantee.

## Credentials and storage

Porkbun credentials remain protected deployment secrets. The origin value is in encrypted private Terraform state and the Lambda configuration. Individual OAuth credentials are not stored in the repository or state. The runtime can append to its audit group. When submissions are enabled, it can decrypt only its named submission-App parameter through SSM; the App value is fetched into memory and never written to Terraform state or a temporary host file.

Service packages use encrypted private S3 storage with HTTPS-only access and separate access logging. Incomplete uploads under `server/` are aborted after seven days. Completed packages transition to Intelligent-Tiering after thirty days, with no expiration or optional asynchronous archive tier. Verification must pass before owner-requested rollback cleanup removes superseded packages.

## Cost and account plan

On 8 December 2026 the AWS API reported the FREE account plan active, US$120 credits and expiry on 8 June 2027. Verify the current balance before relying on it. CloudFront flat-rate plans, including the one named Free, are unavailable to that account plan. This stack uses metered services and does not upgrade the account.

Lambda/API Gateway removes the EC2, disk and public-address costs. WAF, requests, transfer, logs, DNS-related requests and other metered services can still cost money. Use the current [Infracost PR report](https://github.com/stephenlclarke/codex-marketplace/pull/10) and [cost-check guide](COSTS.md); estimates precede credits, tax and unmodelled usage. No paid subscription is enabled automatically.

References: [Lambda pricing](https://aws.amazon.com/lambda/pricing/), [API Gateway pricing](https://aws.amazon.com/api-gateway/pricing/), [AWS account-plan restrictions](https://docs.aws.amazon.com/PricingPlanManager/latest/UserGuide/plans.html), [S3 Intelligent-Tiering](https://docs.aws.amazon.com/AmazonS3/latest/userguide/intelligent-tiering.html).

## First email-code sign-in

Cognito uses the DNS-verified `xyzzy.engineering` SES identity for email codes. The sender is `no-reply@xyzzy.engineering`. Terraform publishes the verification and DKIM records through Porkbun before creating the email-enabled user pool. This does not request SES production access or upgrade the AWS account plan.

The SES account is currently in its sandbox. Each invited recipient, including the owner, must complete SES recipient verification before receiving a sign-in code. Passkey enrolment then follows the first successful email-code sign-in. General delivery to unverified recipients requires separate SES production approval; it is not claimed by a successful infrastructure deployment.

Cognito requires `PASSWORD` in its allowed first-factor list even when users start with email codes and enrol passkeys. The fallback policy requires at least sixteen characters and mixed character types. No password is assigned by this Terraform configuration. The deployment validates the required factor and SES configuration before applying a saved plan.

Passkeys require user verification. Cognito selects its managed-login prefix domain as the relying-party ID when that domain is created. The user-pool configuration leaves the optional relying-party ID unset because the reserved Cognito hostname is not valid until the domain exists. See the [Cognito passkey configuration](https://docs.aws.amazon.com/cognito/latest/developerguide/amazon-cognito-user-pools-authentication-flow-methods.html).

If initial pool configuration fails after AWS creates the pool, first correct the service error and inspect the retained pool. The owner can then manually run the deployment workflow with `recover_user_pool` enabled. Its fixed Make target clears only that pool's failed-creation marker under Terraform's normal state lock, so the saved plan updates the existing pool instead of destroying it. Automatic deployments never enable this recovery.
