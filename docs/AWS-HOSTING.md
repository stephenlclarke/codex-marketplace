# AWS Hosting

## Verified account

On 8 December 2026, the signed-in Safari console and AWS STS both identified account `426770175389`, project **Lift Off Soon**, owned by Stephen Clarke. The chosen region is `eu-north-1` (Stockholm). The console showed US$100 credit and a free-plan end date of 8 June 2027. EC2 reported `t3.micro` and `t4g.micro` as free-tier eligible. No instances or Route 53 hosted zones existed when checked.

The current account uses a six-month credit plan. It does not provide an indefinitely free server. Instance hours, EBS, public IPv4, S3 and transfer consume the available allowance or credit according to their pricing. Do not upgrade the account to a paid plan as part of deployment. The free plan ends when its time or credit runs out. [AWS free-plan rules](https://docs.aws.amazon.com/awsaccountbilling/latest/aboutv2/free-tier.html) and [EC2 eligibility](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/ec2-free-tier-usage.html).

## Service boundary

The server reads a generated release catalogue. Its tools cannot run commands, write to GitHub or call Bedrock. Bearer authentication protects every route except `/health` and the read-only connection instructions at `/connect.codex`. The token is generated on the instance, stored in a root-readable file and is absent from Terraform state and source. Systemd runs the service as an unprivileged user on `127.0.0.1:8000`.

Terraform creates one ARM Amazon Linux 2023 instance, encrypted 8 GiB gp3 disk, private S3 artifact bucket and an instance role limited to artifact reads plus Session Manager. IMDSv2 is mandatory. CPU credits use standard mode. Only ports 80 and 443 are open. Caddy handles certificate validation, HTTP redirects and HTTPS. No SSH ingress, load balancer or NAT gateway is created. The instance has a stable Elastic IP address for outbound package, S3 and SSM access; this address can consume credit even when inbound ports are closed.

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

The deployment role has EC2 change permissions limited to Stockholm, artifact-bucket access, hosting-state access and tagged-instance service checks. It can read and pass the existing instance role but cannot change IAM policies or its own deployment identity. IAM changes and bootstrap changes require the owner profile. Anyone who can change and merge deployment workflows on `main` must be trusted with those deployment permissions and the repository secrets.

The instance downloads a content-addressed artifact from its private bucket, verifies SHA-256, installs hash-locked Python dependencies, generates its token and starts the service. Check cloud-init completion, systemd status, `/health` and authenticated MCP tool discovery through Session Manager. An EC2 running state alone is not a service check.

## Connect and operate

Use an authorised Session Manager shell for server diagnostics. A Session Manager port-forward can map remote port `8000` to a local port. Configure the client with the token using its secret or environment support; never paste the token into a tracked configuration file or command history. `/mcp` requires `Accept: application/json, text/event-stream` as well as bearer authentication.

Terraform owns the `mcp.xyzzy.engineering` A record in Porkbun and a stable Elastic IP. Only that subdomain is managed; existing zone records are preserved. Porkbun credentials are read by the local Terraform provider or GitHub Actions and are never sent to the EC2 instance. Caddy obtains a public certificate through HTTP validation. Shared use beyond the personal client requires per-user authentication and authorisation.

Updating the Terraform artifact replaces the instance and rotates its token. This first version has a short deployment interruption while retaining the Elastic IP. Retain the artifact bucket for recovery. To remove the server, review a Terraform destroy plan. The bucket cannot be deleted while it contains artifacts, so choose retention or explicit object removal before teardown.

## Local network limitation

On the setup Mac, a normal AWS CLI S3 read succeeds but a signed ranged read fails with `SignatureDoesNotMatch`. Terraform's S3 backend uses ranged reads and fails on this network as well. This matches the proxy behaviour described in [Terraform issue 34136](https://github.com/hashicorp/terraform/issues/34136). The precise network device was not identified. State migration wrote the state to S3 and its full contents were verified with a normal CLI read. Use GitHub Actions for hosting plans and applies from this network. Do not start a separate local state or change credentials to work around this error.

This repository uses GitHub's immutable OIDC subject format. The bootstrap trust binds `repo:stephenlclarke@22142777/codex-marketplace@1488444792:environment:aws-deploy` and audience `sts.amazonaws.com`. A name-only subject does not match and was rejected by AWS. Keep the identity precise; do not replace it with a repository-wide wildcard.

## Running cost estimate

On 8 December 2026, AWS's price API quoted Stockholm Linux `t4g.micro` at US$0.0086/hour and standard gp3 at US$0.0836/GiB-month. At 730 hours/month, the instance is about US$6.28 and its 8 GiB disk about US$0.67. One public IPv4 address adds US$3.65 at US$0.005/hour. Light S3 use adds a few cents. Budget about US$11/month before tax and usage beyond this small service. This is an estimate before credits, not an assertion of zero ongoing usage.

The displayed US$100 account credit is shared with other eligible AWS use and expires with the current free-plan conditions. Passkey authentication through a future Cognito Essentials pool should fit within its direct/social 10,000 monthly-active-user free allowance for this small invited group. No user pool or paid Cognito feature has been provisioned. Bedrock jobs, substantial transfer, email/SMS and additional infrastructure are outside this estimate. [EC2 pricing](https://aws.amazon.com/ec2/pricing/on-demand/), [EBS pricing](https://aws.amazon.com/ebs/pricing/), [IPv4 pricing](https://aws.amazon.com/vpc/pricing/) and [Cognito pricing](https://aws.amazon.com/cognito/pricing/).
