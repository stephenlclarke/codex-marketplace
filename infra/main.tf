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
variable "instance_type" {
  type    = string
  default = "t4g.micro"
  validation {
    condition     = contains(["t4g.micro", "t4g.small"], var.instance_type)
    error_message = "Use a small ARM instance eligible for the current free plan."
  }
}

data "aws_vpc" "default" { default = true }
data "aws_subnets" "default" {
  filter {
    name   = "vpc-id"
    values = [data.aws_vpc.default.id]
  }
}
data "aws_ssm_parameter" "ami" {
  name = "/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-arm64"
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
    apply_server_side_encryption_by_default {
      sse_algorithm = "AES256"
    }
  }
}

data "archive_file" "server" {
  type        = "zip"
  output_path = "${path.module}/../build/server.zip"
  source_dir  = "${path.module}/../build/server"

}
resource "aws_s3_object" "server" {
  bucket = aws_s3_bucket.artifacts.id
  key    = "server/${data.archive_file.server.output_sha256}.zip"
  source = data.archive_file.server.output_path
  etag   = data.archive_file.server.output_md5
}

resource "aws_iam_role" "instance" {
  name = "personal-marketplace-instance"
  assume_role_policy = jsonencode({
    Version   = "2012-10-17"
    Statement = [{ Effect = "Allow", Principal = { Service = "ec2.amazonaws.com" }, Action = "sts:AssumeRole" }]
  })
}
resource "aws_iam_role_policy_attachment" "ssm" {
  role       = aws_iam_role.instance.name
  policy_arn = "arn:aws:iam::aws:policy/AmazonSSMManagedInstanceCore"
}
resource "aws_iam_role_policy" "artifacts" {
  role = aws_iam_role.instance.id
  policy = jsonencode({
    Version   = "2012-10-17"
    Statement = [{ Effect = "Allow", Action = "s3:GetObject", Resource = "${aws_s3_bucket.artifacts.arn}/server/*" }]
  })
}
resource "aws_iam_instance_profile" "instance" {
  name = "personal-marketplace-instance"
  role = aws_iam_role.instance.name
}
resource "aws_security_group" "server" {
  name        = "personal-marketplace"
  description = "HTTPS MCP service and ACME certificate validation"
  vpc_id      = data.aws_vpc.default.id
  egress {
    from_port   = 443
    to_port     = 443
    protocol    = "tcp"
    cidr_blocks = ["0.0.0.0/0"]
    description = "Package repositories, S3 and SSM"
  }
}
resource "aws_instance" "server" {
  ami                         = data.aws_ssm_parameter.ami.value
  instance_type               = var.instance_type
  subnet_id                   = sort(data.aws_subnets.default.ids)[0]
  vpc_security_group_ids      = [aws_security_group.server.id]
  associate_public_ip_address = true
  iam_instance_profile        = aws_iam_instance_profile.instance.name
  user_data_replace_on_change = true
  user_data = templatefile("${path.module}/user-data.sh.tftpl", {
    bucket                   = aws_s3_bucket.artifacts.id
    key                      = aws_s3_object.server.key
    sha256                   = data.archive_file.server.output_sha256
    region                   = var.region
    hostname                 = local.hostname
    origin_hostname          = local.origin_hostname
    origin_secret            = random_password.origin.result
    trusted_proxies          = join(" ", data.aws_ip_ranges.cloudfront.cidr_blocks)
    issuer                   = "https://${aws_cognito_user_pool.users.endpoint}"
    client_id                = aws_cognito_user_pool_client.mcp.id
    audit_log_group          = aws_cloudwatch_log_group.audit.name
    login_domain             = "https://${local.auth_host}"
    submission_app_enabled   = var.submission_app_enabled
    submission_app_parameter = local.submission_app_parameter
  })
  metadata_options {
    http_tokens                 = "required"
    http_put_response_hop_limit = 1
  }
  root_block_device {
    volume_type           = "gp3"
    volume_size           = 8
    encrypted             = true
    delete_on_termination = true
  }
  credit_specification { cpu_credits = "standard" }
  tags       = { Name = "personal-marketplace-mcp" }
  depends_on = [aws_iam_role_policy_attachment.ssm, aws_iam_role_policy.artifacts, aws_iam_role_policy.audit, aws_iam_role_policy.submission_app]
}

output "instance_id" { value = aws_instance.server.id }
output "public_ip" { value = aws_eip.server.public_ip }
output "artifact_bucket" { value = aws_s3_bucket.artifacts.id }
