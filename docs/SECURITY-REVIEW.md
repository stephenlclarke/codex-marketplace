# Security Finding Review

Reviewed on 8 December 2026 against the current service and CI boundaries. The Rust MCP service exposes three read tools and a separately authorised submission tool. It does not invoke the repository's maintainer CLI scripts or accept paths, executable names or Git revisions through those tools.

## Corrections

- GitHub event trust uses the owner's immutable actor ID and the source repository ID. The deployment checkout names the repository explicitly and does not persist its checkout credential. This removes reliance on a reassignable login name and prevents a fork checkout in a privileged deployment.
- State and artifact storage enforce HTTPS. Both buckets send best-effort S3 access logs to a separate encrypted private bucket with 90-day retention. The log destination does not log to itself because that would generate recursive logs.
- The origin certificate check waits for initial certificate issuance without disabling certificate or hostname verification. The readiness check still fails if a valid certificate cannot be obtained.

## Maintainer authority boundary

Repository-owned Python tools and their dependencies have been replaced by Rust. The owner CLI in `tools/maintainer` is never exposed through MCP. It uses explicit argument lists and suppresses sensitive command diagnostics. Pricing gets a dedicated token and selected metadata; it does not receive deployment or VCS credentials. GitHub API paths are bounded to the fixed repository's expected comment and diff routes.

## Infrastructure corrections

The deployed service uses Lambda/API Gateway. The prototype instance, root disk, public address, security group and instance identity were retired only after live code, HTTPS, authentication boundaries, origin blocking and all four audit log deliveries were verified on 8 December 2026. Default service/environment tags meet the cost policy. Service-package lifecycle rules abort unfinished uploads and tier retained packages without expiring completed rollback artefacts. Runtime IAM is separate from privileged owner deployment IAM.

## Edge provisioning and logging

The bootstrap-managed deployment policy also provisions CloudFront, ACM, WAF and log delivery. Discovery and creation use wildcard resources; the regional statements are constrained to the declared regions. This is accepted owner administration scope, never an MCP user permission. The policy explicitly denies pricing-plan subscription actions and upgrading the AWS account. Runtime identities cannot assume it or modify it.

CloudFront uses standard logging v2 through explicit delivery source, destination and delivery resources. The legacy inline `logging_config` rule does not recognise these resources. The selected record fields exclude paths, query values, cookies and headers. WAF data protection substitutes credential headers, bodies and query values before sampled data or logs are available. WAF logs also redact URI paths. Both log groups have 90-day retention. The public DNS change depends on both log deliveries.

CodeQL's HTTP URL finding in the icon downloader originates from the deliberately invalid HTTP regression fixture. The downloader rejects non-HTTPS schemes before DNS or a fetch; its client separately enforces HTTPS, disables proxies and refuses redirects. The passing rejection test supports the false-positive review.
