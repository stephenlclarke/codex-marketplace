variable "owner_email" {
  sensitive   = true
  type        = string
  description = "Owner-approved email for initial passkey enrolment; supplied by the deployment environment."
  validation {
    condition     = can(regex("^[^@ ]+@[^@ ]+\\.[^@ ]+$", var.owner_email))
    error_message = "Provide the owner's sign-in email."
  }
}
variable "oauth_callback_urls" {
  type        = set(string)
  description = "Exact approved client callbacks. Register any client-specific redirect shown by the MCP client before sign-in."
  default = [
    "https://chatgpt.com/connector_platform_oauth_redirect",
    "http://localhost:1455/callback",
    "http://localhost:1455/callback/Vieatfp9qdI6",
  ]
  validation {
    condition     = alltrue([for url in var.oauth_callback_urls : startswith(url, "https://") || startswith(url, "http://localhost:")])
    error_message = "OAuth redirects must use HTTPS or an exact local-development localhost callback."
  }
}
locals {
  resource_uri = "https://${local.hostname}/mcp"
  auth_domain  = "marketplace-${var.account_id}"
  auth_host    = "${local.auth_domain}.auth.${var.region}.amazoncognito.com"
}
resource "aws_cognito_user_pool" "users" {
  name                = "personal-marketplace"
  user_pool_tier      = "ESSENTIALS"
  deletion_protection = "ACTIVE"
  mfa_configuration   = "OFF"
  password_policy {
    minimum_length                   = 16
    require_lowercase                = true
    require_uppercase                = true
    require_numbers                  = true
    require_symbols                  = true
    temporary_password_validity_days = 1
  }
  auto_verified_attributes = ["email"]
  alias_attributes         = ["email"]
  username_configuration { case_sensitive = false }
  admin_create_user_config { allow_admin_create_user_only = true }
  sign_in_policy { allowed_first_auth_factors = ["PASSWORD", "EMAIL_OTP", "WEB_AUTHN"] }
  email_configuration {
    email_sending_account = "DEVELOPER"
    source_arn            = aws_ses_domain_identity_verification.login.arn
    from_email_address    = "Marketplace <no-reply@${var.domain}>"
  }
  web_authn_configuration {
    # Cognito selects the prefix domain once it exists. Setting its reserved
    # hostname while creating the pool fails before the domain can be created.
    user_verification = "required"
  }
  account_recovery_setting {
    recovery_mechanism {
      name     = "verified_email"
      priority = 1
    }
  }
  lifecycle { prevent_destroy = true }
}
resource "aws_cognito_user_pool_domain" "login" {
  domain                = local.auth_domain
  user_pool_id          = aws_cognito_user_pool.users.id
  managed_login_version = 2
}
resource "aws_cognito_resource_server" "catalogue" {
  identifier   = local.resource_uri
  name         = "Marketplace read access"
  user_pool_id = aws_cognito_user_pool.users.id
  scope {
    scope_name        = "read"
    scope_description = "Read marketplace help and the released skill catalogue"
  }
}
resource "aws_cognito_user_pool_client" "mcp" {
  name                                 = "marketplace-mcp"
  user_pool_id                         = aws_cognito_user_pool.users.id
  generate_secret                      = false
  allowed_oauth_flows_user_pool_client = true
  allowed_oauth_flows                  = ["code"]
  allowed_oauth_scopes                 = ["openid", "email", "profile", "phone", "${aws_cognito_resource_server.catalogue.identifier}/read"]
  callback_urls                        = setunion(var.oauth_callback_urls, ["https://${local.hostname}/connect.codex"])
  logout_urls                          = ["https://${local.hostname}/connect.codex"]
  supported_identity_providers         = ["COGNITO"]
  explicit_auth_flows                  = ["ALLOW_USER_AUTH", "ALLOW_REFRESH_TOKEN_AUTH"]
  enable_token_revocation              = true
  prevent_user_existence_errors        = "ENABLED"
  access_token_validity                = 5
  id_token_validity                    = 5
  refresh_token_validity               = 1
  token_validity_units {
    access_token  = "minutes"
    id_token      = "minutes"
    refresh_token = "days"
  }
}
resource "aws_cognito_managed_login_branding" "mcp" {
  client_id                   = aws_cognito_user_pool_client.mcp.id
  user_pool_id                = aws_cognito_user_pool.users.id
  use_cognito_provided_values = true
  depends_on                  = [aws_cognito_user_pool_domain.login]
}
resource "aws_cognito_user_group" "readers" {
  name         = "marketplace-readers"
  user_pool_id = aws_cognito_user_pool.users.id
  description  = "Invited users allowed to read the marketplace; no publishing authority"
}
resource "aws_cognito_user" "owner" {
  user_pool_id   = aws_cognito_user_pool.users.id
  username       = "stephenlclarke"
  message_action = "SUPPRESS"
  attributes = {
    email          = var.owner_email
    email_verified = "true"
  }
}
resource "aws_cognito_user_in_group" "owner" {
  user_pool_id = aws_cognito_user_pool.users.id
  group_name   = aws_cognito_user_group.readers.name
  username     = aws_cognito_user.owner.username
}
output "oauth_issuer" { value = "https://${aws_cognito_user_pool.users.endpoint}" }
output "oauth_client_id" { value = aws_cognito_user_pool_client.mcp.id }
output "user_pool_id" { value = aws_cognito_user_pool.users.id }
output "sign_in_domain" { value = "https://${local.auth_host}" }
