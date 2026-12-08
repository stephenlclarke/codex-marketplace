# AWS Hosting

## Verified account

On 8 December 2026, the signed-in Safari console and AWS STS both identified account `426770175389`, project **Lift Off Soon**, owned by Stephen Clarke. The chosen region is `eu-north-1` (Stockholm). The console showed US$100 credit and a free-plan end date of 8 June 2027. EC2 reported `t3.micro` and `t4g.micro` as free-tier eligible. No instances or Route 53 hosted zones existed when checked.

The current account uses a six-month credit plan. It does not provide an indefinitely free server. Instance hours, EBS, public IPv4, S3 and transfer consume the available allowance or credit according to their pricing. Do not upgrade the account to a paid plan as part of deployment. The free plan ends when its time or credit runs out. [AWS free-plan rules](https://docs.aws.amazon.com/awsaccountbilling/latest/aboutv2/free-tier.html) and [EC2 eligibility](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/ec2-free-tier-usage.html).

## Service boundary

The static ARM64 Rust service uses stateless Streamable HTTP and individual Cognito OAuth access tokens. Systemd runs it as an unprivileged user on `127.0.0.1:8000`. Passkeys support normal sign-in after first-time email OTP enrolment. There is no shared-token fallback. Exact client redirect URIs must be approved before use.

Terraform creates one ARM Amazon Linux 2023 instance, an encrypted 8 GiB gp3 disk, private artifact storage, identity resources, a usage-based CloudFront distribution, WAF IP controls and a private CloudWatch audit group with 90-day retention. IMDSv2 is required. CPU credits use standard mode. Port 443 accepts only CloudFront origin traffic, with a separate secret header checked by Caddy. Port 80 remains available for ACME certificate renewal. SSH and port 8000 are closed. No load balancer or NAT gateway is created.

The service reads its generated release catalogue at startup. A separately configured GitHub App lets authorised submitters open skill PRs. It cannot merge or publish. Only shared skills are supported. The App configuration is fetched from the standard SecureString parameter `/personal-marketplace/github-app` into a restricted root-managed file at boot. Terraform stores no copy of that value. Submissions are unavailable until the owner configures and enables the App. See [submission operations](SUBMISSIONS.md).

## Deploy

Authenticate the AWS CLI to this personal account and confirm `aws sts get-caller-identity` returns the account above. Do not use an employer's profile. Select that personal profile through `AWS_PROFILE` for Terraform.

The first owner-run bootstrap creates the encrypted, versioned state bucket and GitHub OIDC deployment role with `make bootstrap-init bootstrap-plan bootstrap-apply`. Its small bootstrap stack has local state and must be retained by the owner. Normal hosting state lives in the encrypted S3 backend configured by `infra/backend.hcl`, with native state locking. The initial hosting state was migrated with `make infra-migrate`.

For subsequent deployment, select the personal AWS profile and provide `PORKBUN_API_KEY` and `PORKBUN_SECRET_KEY` through the environment. Build from the generated `release` branch, then run:

```sh
make ci-deps
make aws-deploy aws-verify
```

`aws-deploy` calls `catalogue`, `infra-init`, `infra-plan` and `infra-apply`. The plan is saved before it is applied. Run `make catalogue infra-init infra-plan` separately when an owner wants to review the plan first. Do not commit state, plans, credentials or tokens.

GitHub Actions calls these same targets after a successful marketplace release, or through the manual **Deploy AWS MCP service** workflow on `main`. It checks out `release`. The `aws-deploy` environment permits only `main`. Its role is selected by `AWS_DEPLOY_ROLE_ARN` and trusts only this repository's deployment environment. Porkbun credentials are repository Actions secrets. No AWS access keys are stored in GitHub.

The deployment role provisions the named service infrastructure, including its runtime IAM policies, Cognito identity, CloudFront, WAF, ACM and logging. It cannot change its own deployment identity or policies. Its security policy explicitly denies CloudFront pricing-plan creation, approval, changes and cancellation, and upgrading the AWS account plan. Bootstrap policy changes require the owner profile. Anyone who can change and merge deployment workflows on `main` must be trusted with those deployment permissions and the repository secrets.

The instance downloads a content-addressed artifact from its private bucket, verifies SHA-256 and starts the static Rust binary. The artifact contains no Python runtime or package installer. Check cloud-init, systemd, public health, OAuth metadata, unauthenticated rejection and audit delivery. Then verify an actual authenticated tool call through the intended client. An EC2 running state or a health response does not prove user sign-in.

## Connect and operate

Use an authorised Session Manager shell for diagnostics. Client credentials stay in the client's secure OAuth connection. Never paste passwords, codes, access tokens or refresh tokens into chat or tracked files. `/mcp` requires `Accept: application/json, text/event-stream` and a valid resource-bound access token.

Terraform owns the public `mcp.xyzzy.engineering` CNAME to CloudFront, the `origin-mcp.xyzzy.engineering` A record to the Elastic IP, and ACM DNS-validation records in Porkbun. Existing unrelated records are preserved. Porkbun credentials never reach EC2. Caddy obtains and renews the origin certificate through HTTP validation. CloudFront and WAF use standard usage-based pricing. Private CloudWatch groups retain metadata-only CloudFront standard logs and redacted WAF logs for 90 days. Application and origin logs record authenticated interaction and connection outcomes. DNS switches to CloudFront only after both edge log deliveries are configured.

Updating the binary or boot configuration replaces the instance while retaining its Elastic IP. Expect a short deployment interruption. Retain artifact storage and bootstrap state for recovery. Review a destroy plan before teardown; Cognito deletion protection prevents accidental pool removal.

## Local network limitation

On the setup Mac, a normal AWS CLI S3 read succeeds but a signed ranged read fails with `SignatureDoesNotMatch`. Terraform's S3 backend uses ranged reads and fails on this network as well. This matches the proxy behaviour described in [Terraform issue 34136](https://github.com/hashicorp/terraform/issues/34136). The precise network device was not identified. State migration wrote the state to S3 and its full contents were verified with a normal CLI read. Use GitHub Actions for hosting plans and applies from this network. Do not start a separate local state or change credentials to work around this error.

This repository uses GitHub's immutable OIDC subject format. The bootstrap trust binds `repo:stephenlclarke@22142777/codex-marketplace@1488444792:environment:aws-deploy` and audience `sts.amazonaws.com`. A name-only subject does not match and was rejected by AWS. Keep the identity precise; do not replace it with a repository-wide wildcard.

## Running cost estimate

On 8 December 2026, AWS's price API quoted Stockholm Linux `t4g.micro` at US$0.0086/hour and standard gp3 at US$0.0836/GiB-month. At 730 hours/month, the instance is about US$6.28 and its 8 GiB disk about US$0.67. One public IPv4 address adds US$3.65 at US$0.005/hour. Light S3 use adds a few cents. Budget about US$18/month before credits, tax and usage beyond this small service, including about US$7 for the WAF ACL and two rules. Request, transfer and log charges depend on use. This is an estimate before credits, not an assertion of zero ongoing usage.

On 8 December 2026, the AWS account API reported the FREE account plan active, US$120 remaining credits and expiry on 8 June 2027. These credits are shared with other eligible AWS use. Verify their current balance before relying on them. Cognito Essentials direct/social sign-in has a 10,000 monthly-active-user free allowance; verify current account eligibility and usage. AWS Free account plans cannot use CloudFront flat-rate subscriptions, including Free. This deployment uses standard usage-based CloudFront and WAF; it does not upgrade the account. CloudWatch log ingestion, storage and queries, S3 access logging, email and KMS requests can add usage charges. SecureString uses the AWS-managed SSM key and standard parameter tier. Bedrock jobs, substantial transfer, email/SMS and additional infrastructure are outside this estimate. [EC2 pricing](https://aws.amazon.com/ec2/pricing/on-demand/), [EBS pricing](https://aws.amazon.com/ebs/pricing/), [IPv4 pricing](https://aws.amazon.com/vpc/pricing/) and [Cognito pricing](https://aws.amazon.com/cognito/pricing/).

AWS has announced revised WAF pricing from 1 February 2027: resource protection at US$0.01/hour plus request charges. Recheck the estimate at that date. [AWS WAF pricing announcement](https://aws.amazon.com/blogs/security/introducing-aws-waf-simplified-pricing/). PR cost analysis and deployment baselines are described in [COSTS.md](COSTS.md).
