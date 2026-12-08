# Security Finding Review

Reviewed on 8 December 2026 against the current service and CI boundaries. The Rust MCP service exposes three read tools and a separately authorised submission tool. It does not invoke the repository's maintainer CLI scripts or accept paths, executable names or Git revisions through those tools.

## Corrections

- GitHub event trust uses the owner's immutable actor ID and the source repository ID. The deployment checkout names the repository explicitly and does not persist its checkout credential. This removes reliance on a reassignable login name and prevents a fork checkout in a privileged deployment.
- State and artifact storage enforce HTTPS. Both buckets send best-effort S3 access logs to a separate encrypted private bucket with 90-day retention. The log destination does not log to itself because that would generate recursive logs.
- The origin certificate check waits for initial certificate issuance without disabling certificate or hostname verification. The readiness check still fails if a valid certificate cannot be obtained.

## Local CLI findings

The reported LLM argument/path findings in `build_catalogue.py`, `candidate_check.py`, `check_secrets.py`, `conventional_commits.py`, `create_skill_tags.py`, `install_smoke_test.py`, `prepare_release.py` `release_marker.py` and `configure_submissions.py` do not cross the MCP trust boundary. These are owner-run or trusted-CI maintenance commands. Their explicit file, executable and Git-ref arguments are intentionally controlled by that local operator. Subprocesses use argument lists without shell interpolation. The server does not import or expose these command runners to remote callers.

Those findings are reviewed as false positives for the deployed service. They are not a claim that it is safe to run arbitrary commands suggested by an untrusted chat. The Rust submission tool validates bounded skill fields and generates fixed paths in its own boundary. It does not expose these helpers as generic command-execution tools.

## Intentional deployment permissions

The instance has a public IP so the requested small EC2-hosted MCP service can serve HTTPS without a paid load balancer or NAT gateway. Its inbound rules allow only HTTP certificate validation/redirects and authenticated HTTPS. SSH and the application port are closed. This public-address finding is accepted for that explicit design.

The owner-only GitHub deployment role has regional EC2 provisioning permissions, including wildcard resources needed during creation and discovery. It is a privileged infrastructure identity, not an MCP-user identity. Trust is bound to the immutable repository identity and the protected deployment environment. Only the owner may publish or deploy; the role cannot edit IAM policies or its own identity. This broader EC2 provisioning scope is an accepted owner-deployment trade-off. Reassess it before delegating infrastructure administration or adding tenants. The runtime role only reads its artifact prefix and supports Session Manager.

These decisions do not permit public submission, shared-token writes or direct publishing by another user. Future submission permission must be separate from both read access and infrastructure deployment.

The local-CLI findings were marked false positive in SonarQube Cloud. The public-instance and privileged owner-deployment findings were accepted with the boundaries above. They were not hidden by disabling the security rules or excluding the source files. The storage controls are declared in `storage-security.tf` beside each stack. The deployed bucket policies and logging configuration were checked through the AWS API: both source buckets deny insecure transport and log to the audit bucket. Remaining cross-file storage warnings and workflow warnings were reviewed against those controls. The audit destination intentionally does not log to itself, to prevent recursive log generation.

## Edge provisioning and logging

The bootstrap-managed deployment policy also provisions CloudFront, ACM, WAF and log delivery. Discovery and creation use wildcard resources; the regional statements are constrained to the declared regions. This is accepted owner administration scope, never an MCP user permission. The policy explicitly denies pricing-plan subscription actions and upgrading the AWS account. Runtime identities cannot assume it or modify it.

CloudFront uses standard logging v2 through explicit delivery source, destination and delivery resources. The legacy inline `logging_config` rule does not recognise these resources. The selected record fields exclude paths, query values, cookies and headers. WAF data protection substitutes credential headers, bodies and query values before sampled data or logs are available. WAF logs also redact URI paths. Both log groups have 90-day retention. The public DNS change depends on both log deliveries.

CodeQL's HTTP URL finding in the icon downloader originates from the deliberately invalid HTTP regression fixture. The downloader rejects non-HTTPS schemes before DNS or a fetch; its client separately enforces HTTPS, disables proxies and refuses redirects. The passing rejection test supports the false-positive review.
