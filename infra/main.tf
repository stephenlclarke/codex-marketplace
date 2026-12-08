terraform {
  required_version = ">= 1.10.0"
  backend "s3" {}
  required_providers {
    aws     = { source = "hashicorp/aws", version = "~> 6.0" }
    random  = { source = "hashicorp/random", version = "~> 3.7" }
    archive = { source = "hashicorp/archive", version = "~> 2.7" }
    porkbun = { source = "jianyuan/porkbun", version = "~> 0.4.0" }
  }
}
provider "aws" {
  region              = var.region
  allowed_account_ids = [var.account_id]
  default_tags { tags = { Project = "personal-marketplace", ManagedBy = "Terraform", Service = "marketplace", Environment = "Prod" } }
}
variable "region" {
  type    = string
  default = "eu-north-1"
}
variable "account_id" {
  type    = string
  default = "426770175389"
}
resource "aws_s3_bucket" "artifacts" {
  bucket = "personal-marketplace-${var.account_id}-${var.region}"
}
resource "aws_s3_bucket_public_access_block" "artifacts" {
  bucket                  = aws_s3_bucket.artifacts.id
  block_public_acls       = true
  block_public_policy     = true
  ignore_public_acls      = true
  restrict_public_buckets = true
}
resource "aws_s3_bucket_server_side_encryption_configuration" "artifacts" {
  bucket = aws_s3_bucket.artifacts.id
  rule {
    apply_server_side_encryption_by_default { sse_algorithm = "AES256" }
  }
}
data "archive_file" "server" {
  type        = "zip"
  output_path = "${path.module}/../build/server.zip"
  source_dir  = "${path.module}/../build/server"
}
resource "aws_s3_object" "lambda_package" {
  bucket = aws_s3_bucket.artifacts.id
  key    = "server/${data.archive_file.server.output_sha256}.zip"
  source = data.archive_file.server.output_path
  etag   = data.archive_file.server.output_md5
}
resource "aws_iam_role" "runtime" {
  name = "personal-marketplace-lambda"
  assume_role_policy = jsonencode({
    Version   = "2012-10-17"
    Statement = [{ Effect = "Allow", Action = "sts:AssumeRole", Principal = { Service = "lambda.amazonaws.com" } }]
  })
}
resource "aws_lambda_function" "mcp" {
  function_name    = "personal-marketplace-mcp"
  role             = aws_iam_role.runtime.arn
  runtime          = "provided.al2023"
  handler          = "bootstrap"
  architectures    = ["arm64"]
  s3_bucket        = aws_s3_object.lambda_package.bucket
  s3_key           = aws_s3_object.lambda_package.key
  source_code_hash = data.archive_file.server.output_base64sha256
  memory_size      = 256
  timeout          = 30
  publish          = true
  # The FREE account currently has a ten-execution account-wide quota. API
  # throttles and WAF limit incoming traffic without reserving that shared quota.
  reserved_concurrent_executions = -1
  environment {
    variables = {
      MARKETPLACE_CATALOGUE              = "/var/task/catalogue.json"
      MARKETPLACE_PUBLIC_HOST            = local.hostname
      MARKETPLACE_ISSUER                 = "https://${aws_cognito_user_pool.users.endpoint}"
      MARKETPLACE_CLIENT_IDS             = aws_cognito_user_pool_client.mcp.id
      MARKETPLACE_LOGIN_DOMAIN           = "https://${local.auth_host}"
      MARKETPLACE_ORIGIN_SECRET          = random_password.origin.result
      MARKETPLACE_ACCOUNT_ID             = var.account_id
      MARKETPLACE_API_ID                 = aws_apigatewayv2_api.mcp.id
      MARKETPLACE_ARTIFACT_SHA256        = data.archive_file.server.output_sha256
      MARKETPLACE_SUBMISSION_APP_ENABLED = tostring(var.submission_app_enabled)
    }
  }
  logging_config {
    log_format = "Text"
    log_group  = aws_cloudwatch_log_group.audit.name
  }
  depends_on = [aws_iam_role_policy.runtime_audit, aws_iam_role_policy.submission_app]
}
output "artifact_bucket" { value = aws_s3_bucket.artifacts.id }
output "artifact_key" { value = aws_s3_object.lambda_package.key }
output "artifact_sha256" { value = data.archive_file.server.output_sha256 }
output "lambda_code_sha256" { value = data.archive_file.server.output_base64sha256 }
output "lambda_function_name" { value = aws_lambda_function.mcp.function_name }
