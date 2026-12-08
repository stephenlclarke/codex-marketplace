provider "aws" {
  alias               = "edge"
  region              = "us-east-1"
  allowed_account_ids = [var.account_id]
  default_tags { tags = { Project = "personal-marketplace", ManagedBy = "Terraform", Service = "marketplace", Environment = "Prod" } }
}
locals { origin_hostname = "origin-${var.subdomain}.${var.domain}" }
resource "random_password" "origin" {
  length  = 48
  special = false
}
resource "aws_acm_certificate" "viewer" {
  provider          = aws.edge
  domain_name       = local.hostname
  validation_method = "DNS"
  lifecycle { create_before_destroy = true }
}
resource "porkbun_dns_record" "certificate" {
  for_each = {
    for option in aws_acm_certificate.viewer.domain_validation_options : option.domain_name => {
      name    = option.resource_record_name
      type    = option.resource_record_type
      content = option.resource_record_value
    }
  }
  domain    = var.domain
  subdomain = trimsuffix(trimsuffix(each.value.name, "."), ".${var.domain}")
  type      = each.value.type
  content   = each.value.content
  ttl       = 600
  notes     = "Marketplace edge certificate validation"
}
resource "aws_acm_certificate_validation" "viewer" {
  provider                = aws.edge
  certificate_arn         = aws_acm_certificate.viewer.arn
  validation_record_fqdns = [for record in porkbun_dns_record.certificate : "${record.subdomain}.${var.domain}"]
}
resource "aws_wafv2_web_acl" "edge" {
  provider = aws.edge
  name     = "personal-marketplace"
  scope    = "CLOUDFRONT"
  default_action {
    allow {}
  }
  data_protection_config {
    data_protection {
      action = "SUBSTITUTION"
      field {
        field_type = "SINGLE_HEADER"
        field_keys = ["authorization", "cookie", "proxy-authorization", "x-api-key", "x-marketplace-origin"]
      }
    }
    data_protection {
      action = "SUBSTITUTION"
      field { field_type = "QUERY_STRING" }
    }
    data_protection {
      action = "SUBSTITUTION"
      field { field_type = "BODY" }
    }
  }
  rule {
    name     = "ip-rate-limit"
    priority = 1
    action {
      block {}
    }
    statement {
      rate_based_statement {
        limit                 = 1200
        aggregate_key_type    = "IP"
        evaluation_window_sec = 300
      }
    }
    visibility_config {
      cloudwatch_metrics_enabled = true
      metric_name                = "marketplace-rate-limits"
      sampled_requests_enabled   = true
    }
  }
  rule {
    name     = "known-malicious-addresses"
    priority = 2
    override_action {
      none {}
    }
    statement {
      managed_rule_group_statement {
        name        = "AWSManagedRulesAmazonIpReputationList"
        vendor_name = "AWS"
      }
    }
    visibility_config {
      cloudwatch_metrics_enabled = true
      metric_name                = "marketplace-ip-reputation"
      sampled_requests_enabled   = true
    }
  }
  visibility_config {
    cloudwatch_metrics_enabled = true
    metric_name                = "marketplace-edge"
    sampled_requests_enabled   = true
  }
}
data "aws_cloudfront_cache_policy" "disabled" {
  provider = aws.edge
  name     = "Managed-CachingDisabled"
}
data "aws_cloudfront_origin_request_policy" "viewer" {
  provider = aws.edge
  name     = "Managed-AllViewerExceptHostHeader"
}
resource "aws_cloudfront_distribution" "mcp" {
  provider        = aws.edge
  enabled         = true
  is_ipv6_enabled = true
  comment         = "Authenticated marketplace MCP with metered edge protection"
  aliases         = [local.hostname]
  http_version    = "http2and3"
  price_class     = "PriceClass_All"
  web_acl_id      = aws_wafv2_web_acl.edge.arn
  origin {
    domain_name = local.origin_hostname
    origin_id   = "marketplace-instance"
    custom_header {
      name  = "X-Marketplace-Origin"
      value = random_password.origin.result
    }
    custom_origin_config {
      http_port              = 80
      https_port             = 443
      origin_protocol_policy = "https-only"
      origin_ssl_protocols   = ["TLSv1.2"]
      origin_read_timeout    = 30
    }
  }
  default_cache_behavior {
    target_origin_id           = "marketplace-instance"
    viewer_protocol_policy     = "https-only"
    allowed_methods            = ["GET", "HEAD", "OPTIONS", "PUT", "POST", "PATCH", "DELETE"]
    cached_methods             = ["GET", "HEAD"]
    response_headers_policy_id = aws_cloudfront_response_headers_policy.mcp.id
    cache_policy_id            = data.aws_cloudfront_cache_policy.disabled.id
    origin_request_policy_id   = data.aws_cloudfront_origin_request_policy.viewer.id
    compress                   = false
  }
  restrictions {
    geo_restriction { restriction_type = "none" }
  }
  viewer_certificate {
    acm_certificate_arn      = aws_acm_certificate_validation.viewer.certificate_arn
    ssl_support_method       = "sni-only"
    minimum_protocol_version = "TLSv1.2_2025"
  }
  depends_on = [porkbun_dns_record.origin, aws_apigatewayv2_api_mapping.origin, aws_lambda_permission.gateway, aws_apigatewayv2_route.mcp, aws_apigatewayv2_route.public]
}
output "edge_distribution_id" { value = aws_cloudfront_distribution.mcp.id }

# The AWS Free account plan cannot subscribe to flat-rate plans, including FREE.
# Standard usage-based CloudFront/WAF uses eligible account credits without upgrading.
resource "aws_cloudwatch_log_group" "edge" {
  provider          = aws.edge
  name              = "aws-waf-logs-personal-marketplace"
  retention_in_days = 90
  skip_destroy      = true
}
resource "aws_wafv2_web_acl_logging_configuration" "edge" {
  provider                = aws.edge
  resource_arn            = aws_wafv2_web_acl.edge.arn
  log_destination_configs = [aws_cloudwatch_log_group.edge.arn]
  redacted_fields {
    uri_path {}
  }
  redacted_fields {
    query_string {}
  }
}
output "edge_audit_log_group" { value = aws_cloudwatch_log_group.edge.name }

# Standard logging v2 selects metadata only: no paths, queries, cookies or headers.
resource "aws_cloudwatch_log_group" "cloudfront" {
  provider          = aws.edge
  name              = "personal-marketplace-cloudfront"
  retention_in_days = 90
  skip_destroy      = true
}
resource "aws_cloudwatch_log_delivery_source" "cloudfront" {
  provider     = aws.edge
  name         = "personal-marketplace-cloudfront"
  log_type     = "ACCESS_LOGS"
  resource_arn = aws_cloudfront_distribution.mcp.arn
}
resource "aws_cloudwatch_log_delivery_destination" "cloudfront" {
  provider      = aws.edge
  name          = "personal-marketplace-cloudfront"
  output_format = "json"
  delivery_destination_configuration {
    destination_resource_arn = aws_cloudwatch_log_group.cloudfront.arn
  }
}
resource "aws_cloudwatch_log_delivery" "cloudfront" {
  provider                 = aws.edge
  delivery_source_name     = aws_cloudwatch_log_delivery_source.cloudfront.name
  delivery_destination_arn = aws_cloudwatch_log_delivery_destination.cloudfront.arn
  record_fields = [
    "date", "time", "c-ip", "cs-method", "sc-status", "cs-protocol",
    "time-taken", "x-edge-request-id", "x-edge-result-type",
    "x-edge-response-result-type", "ssl-protocol", "ssl-cipher"
  ]
}
output "cloudfront_audit_log_group" { value = aws_cloudwatch_log_group.cloudfront.name }

# Gateway authentication failures occur before Lambda. Always publish the same
# MCP OAuth challenge so clients can discover the protected resource reliably.
resource "aws_cloudfront_response_headers_policy" "mcp" {
  provider = aws.edge
  name     = "personal-marketplace-security"
  custom_headers_config {
    items {
      header   = "WWW-Authenticate"
      value    = "Bearer resource_metadata=\"https://${local.hostname}/.well-known/oauth-protected-resource\", scope=\"${local.resource_uri}/read\""
      override = true
    }
    items {
      header   = "Cache-Control"
      value    = "no-store"
      override = true
    }
  }
  security_headers_config {
    content_type_options { override = true }
    referrer_policy {
      referrer_policy = "no-referrer"
      override        = true
    }
    strict_transport_security {
      access_control_max_age_sec = 31536000
      override                   = true
    }
  }
}
