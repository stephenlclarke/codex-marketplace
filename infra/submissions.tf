variable "submission_app_enabled" {
  type        = bool
  default     = false
  description = "Enable only after the owner installs the submission App and stores its configuration in the named SecureString parameter."
}

locals {
  submission_app_parameter = "/personal-marketplace/github-app"
  submission_parameter_arn = "arn:aws:ssm:${var.region}:${var.account_id}:parameter${local.submission_app_parameter}"
}

# The value is owner-managed and is never read into Terraform state or a plan.
resource "aws_iam_role_policy" "submission_app" {
  count = var.submission_app_enabled ? 1 : 0
  name  = "marketplace-submission-app"
  role  = aws_iam_role.runtime.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      { Effect = "Allow", Action = "ssm:GetParameter", Resource = local.submission_parameter_arn },
      {
        Effect   = "Allow"
        Action   = "kms:Decrypt"
        Resource = "arn:aws:kms:${var.region}:${var.account_id}:key/*"
        Condition = {
          StringEquals = {
            "kms:ViaService"                      = "ssm.${var.region}.amazonaws.com"
            "kms:EncryptionContext:PARAMETER_ARN" = local.submission_parameter_arn
          }
        }
      }
    ]
  })
}
