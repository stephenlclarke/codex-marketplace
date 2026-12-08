terraform {
  required_version = ">= 1.9.0"
  required_providers {
    aws = { source = "hashicorp/aws", version = "~> 6.0" }
  }
}
provider "aws" {
  region              = "eu-north-1"
  allowed_account_ids = ["426770175389"]
  default_tags { tags = { Project = "personal-marketplace", ManagedBy = "Terraform", Service = "marketplace", Environment = "Prod" } }
}
locals {
  state_bucket    = "personal-marketplace-state-426770175389"
  artifact_bucket = "personal-marketplace-426770175389-eu-north-1"
}
resource "aws_s3_bucket" "state" {
  bucket = local.state_bucket
  lifecycle { prevent_destroy = true }
}
resource "aws_s3_bucket_versioning" "state" {
  bucket = aws_s3_bucket.state.id
  versioning_configuration { status = "Enabled" }
}
resource "aws_s3_bucket_public_access_block" "state" {
  bucket                  = aws_s3_bucket.state.id
  block_public_acls       = true
  block_public_policy     = true
  ignore_public_acls      = true
  restrict_public_buckets = true
}
resource "aws_s3_bucket_server_side_encryption_configuration" "state" {
  bucket = aws_s3_bucket.state.id
  rule {
    apply_server_side_encryption_by_default { sse_algorithm = "AES256" }
  }
}
resource "aws_iam_openid_connect_provider" "github" {
  url            = "https://token.actions.githubusercontent.com"
  client_id_list = ["sts.amazonaws.com"]
}
resource "aws_iam_role" "deploy" {
  name = "personal-marketplace-github-deploy"
  assume_role_policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect    = "Allow", Action = "sts:AssumeRoleWithWebIdentity"
      Principal = { Federated = aws_iam_openid_connect_provider.github.arn }
      Condition = { StringEquals = {
        "token.actions.githubusercontent.com:aud" = "sts.amazonaws.com"
        "token.actions.githubusercontent.com:sub" = "repo:stephenlclarke@22142777/codex-marketplace@1488444792:environment:aws-deploy"
      } }
    }]
  })
}
resource "aws_iam_role_policy" "deploy" {
  role = aws_iam_role.deploy.name
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      { Effect = "Allow", Action = "freetier:GetAccountPlanState", Resource = "*" },
      {
        Effect   = "Allow"
        Action   = ["s3:CreateBucket", "s3:DeleteBucket", "s3:Get*", "s3:ListBucket", "s3:PutBucketPolicy", "s3:DeleteBucketPolicy", "s3:PutBucketPublicAccessBlock", "s3:PutEncryptionConfiguration", "s3:PutBucketLogging", "s3:PutLifecycleConfiguration", "s3:PutBucketTagging", "s3:ListTagsForResource", "s3:TagResource", "s3:UntagResource"]
        Resource = "arn:aws:s3:::${local.artifact_bucket}"
      },
      { Effect = "Allow", Action = ["s3:GetObject", "s3:PutObject", "s3:DeleteObject", "s3:GetObjectTagging", "s3:PutObjectTagging", "s3:DeleteObjectTagging"], Resource = "arn:aws:s3:::${local.artifact_bucket}/server/*" },
      { Effect = "Allow", Action = ["s3:ListBucket", "s3:GetBucketLocation"], Resource = aws_s3_bucket.state.arn },
      { Effect = "Allow", Action = ["s3:GetObject", "s3:PutObject"], Resource = "${aws_s3_bucket.state.arn}/hosting/terraform.tfstate" },
      { Effect = "Allow", Action = ["s3:GetObject", "s3:PutObject", "s3:DeleteObject"], Resource = "${aws_s3_bucket.state.arn}/hosting/terraform.tfstate.tflock" },
      {
        Effect   = "Allow"
        Action   = ["iam:GetRole", "iam:CreateRole", "iam:DeleteRole", "iam:UpdateAssumeRolePolicy", "iam:ListRolePolicies", "iam:ListAttachedRolePolicies", "iam:GetRolePolicy", "iam:PutRolePolicy", "iam:DeleteRolePolicy", "iam:TagRole", "iam:UntagRole"]
        Resource = "arn:aws:iam::426770175389:role/personal-marketplace-lambda"
      },
      { Effect = "Allow", Action = "iam:PassRole", Resource = "arn:aws:iam::426770175389:role/personal-marketplace-lambda", Condition = { StringEquals = { "iam:PassedToService" = "lambda.amazonaws.com" } } },
      {
        Effect   = "Allow"
        Action   = ["lambda:CreateFunction", "lambda:GetFunction", "lambda:GetFunctionConfiguration", "lambda:GetFunctionCodeSigningConfig", "lambda:UpdateFunctionCode", "lambda:UpdateFunctionConfiguration", "lambda:DeleteFunction", "lambda:PublishVersion", "lambda:ListVersionsByFunction", "lambda:GetPolicy", "lambda:AddPermission", "lambda:RemovePermission", "lambda:ListTags", "lambda:TagResource", "lambda:UntagResource", "lambda:GetFunctionConcurrency", "lambda:PutFunctionConcurrency", "lambda:DeleteFunctionConcurrency"]
        Resource = ["arn:aws:lambda:eu-north-1:426770175389:function:personal-marketplace-mcp", "arn:aws:lambda:eu-north-1:426770175389:function:personal-marketplace-mcp:*"]
      },
      {
        Effect   = "Allow"
        Action   = ["apigateway:GET", "apigateway:POST", "apigateway:PUT", "apigateway:PATCH", "apigateway:DELETE"]
        Resource = ["arn:aws:apigateway:eu-north-1::/apis", "arn:aws:apigateway:eu-north-1::/apis/*", "arn:aws:apigateway:eu-north-1::/domainnames", "arn:aws:apigateway:eu-north-1::/domainnames/*", "arn:aws:apigateway:eu-north-1::/tags/*"]
      },
      # HTTP API CreateStage checks this literal action on its stage collection,
      # in addition to POST and the encoded /tags route permissions.
      {
        Effect   = "Allow"
        Action   = "apigateway:TagResource"
        Resource = ["arn:aws:apigateway:eu-north-1::/apis/*/stages", "arn:aws:apigateway:eu-north-1::/apis/*/stages/*"]
      },
      { Effect = "Allow", Action = ["logs:FilterLogEvents", "logs:GetLogEvents", "logs:DescribeLogStreams"], Resource = ["arn:aws:logs:eu-north-1:426770175389:log-group:/personal-marketplace/audit:*", "arn:aws:logs:eu-north-1:426770175389:log-group:/personal-marketplace/gateway:*"] }
    ]
  })
}
output "deploy_role_arn" { value = aws_iam_role.deploy.arn }
