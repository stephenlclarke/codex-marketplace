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

resource "aws_eip" "server" {
  domain   = "vpc"
  instance = aws_instance.server.id
  tags     = { Name = "personal-marketplace-mcp" }
}
resource "porkbun_dns_record" "mcp" {
  domain     = var.domain
  subdomain  = var.subdomain
  type       = "CNAME"
  content    = aws_cloudfront_distribution.mcp.domain_name
  ttl        = 600
  notes      = "Managed by personal marketplace Terraform"
  depends_on = [aws_wafv2_web_acl_logging_configuration.edge, aws_cloudwatch_log_delivery.cloudfront]
}
resource "aws_vpc_security_group_ingress_rule" "https" {
  security_group_id = aws_security_group.server.id
  ip_protocol       = "tcp"
  from_port         = 443
  to_port           = 443
  prefix_list_id    = data.aws_ec2_managed_prefix_list.cloudfront.id
  description       = "Only CloudFront may reach the HTTPS origin"
}
resource "aws_vpc_security_group_ingress_rule" "acme" {
  security_group_id = aws_security_group.server.id
  ip_protocol       = "tcp"
  from_port         = 80
  to_port           = 80
  cidr_ipv4         = "0.0.0.0/0"
  description       = "ACME HTTP validation and redirect to HTTPS"
}
output "mcp_url" { value = "https://${local.hostname}/mcp" }

resource "porkbun_dns_record" "origin" {
  domain    = var.domain
  subdomain = "origin-${var.subdomain}"
  type      = "A"
  content   = aws_eip.server.public_ip
  ttl       = 600
  notes     = "Restricted marketplace origin; HTTPS accepts only CloudFront"
}
