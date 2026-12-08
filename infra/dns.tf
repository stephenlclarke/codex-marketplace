# Credentials come from PORKBUN_API_KEY and PORKBUN_SECRET_KEY, never TF variables.
provider "porkbun" {}

variable "domain" {
  type    = string
  default = "xyzzy.engineering"
  validation {
    condition     = can(regex("^[a-z0-9]+([.-][a-z0-9]+)*\\.[a-z]+$", var.domain))
    error_message = "Use a DNS domain without a scheme, port or path."
  }
}
variable "subdomain" {
  type    = string
  default = "mcp"
  validation {
    condition     = can(regex("^[a-z0-9]+(-[a-z0-9]+)*$", var.subdomain))
    error_message = "Use one lowercase DNS label."
  }
}
locals { hostname = "${var.subdomain}.${var.domain}" }

resource "porkbun_dns_record" "mcp" {
  domain     = var.domain
  subdomain  = var.subdomain
  type       = "CNAME"
  content    = aws_cloudfront_distribution.mcp.domain_name
  ttl        = 600
  notes      = "Managed by personal marketplace Terraform"
  depends_on = [aws_wafv2_web_acl_logging_configuration.edge, aws_cloudwatch_log_delivery.cloudfront]
}
output "mcp_url" { value = "https://${local.hostname}/mcp" }

resource "porkbun_dns_record" "origin" {
  domain    = var.domain
  subdomain = "origin-${var.subdomain}"
  type      = "CNAME"
  content   = aws_apigatewayv2_domain_name.origin.domain_name_configuration[0].target_domain_name
  ttl       = 600
  notes     = "Marketplace API origin; private header and OAuth enforced"
}
