# Public HTTP transport; end-user OAuth and the private origin check are separate.
resource "aws_apigatewayv2_api" "mcp" {
  name                         = "personal-marketplace"
  protocol_type                = "HTTP"
  disable_execute_api_endpoint = true
}
resource "aws_apigatewayv2_integration" "mcp" {
  api_id                 = aws_apigatewayv2_api.mcp.id
  integration_type       = "AWS_PROXY"
  integration_uri        = aws_lambda_function.mcp.invoke_arn
  payload_format_version = "2.0"
  timeout_milliseconds   = 30000
}
resource "aws_apigatewayv2_authorizer" "users" {
  api_id           = aws_apigatewayv2_api.mcp.id
  authorizer_type  = "JWT"
  identity_sources = ["$request.header.Authorization"]
  name             = "marketplace-users"
  jwt_configuration {
    audience = [local.resource_uri]
    issuer   = "https://${aws_cognito_user_pool.users.endpoint}"
  }
}
resource "aws_apigatewayv2_route" "mcp" {
  api_id               = aws_apigatewayv2_api.mcp.id
  route_key            = "ANY /mcp"
  target               = "integrations/${aws_apigatewayv2_integration.mcp.id}"
  authorization_type   = "JWT"
  authorizer_id        = aws_apigatewayv2_authorizer.users.id
  authorization_scopes = ["${local.resource_uri}/read"]
}
# These exact routes contain only public health, connection and OAuth metadata.
resource "aws_apigatewayv2_route" "public" {
  for_each = toset([
    "GET /health", "GET /connect.codex",
    "GET /.well-known/oauth-protected-resource",
    "GET /.well-known/oauth-protected-resource/mcp"
  ])
  api_id             = aws_apigatewayv2_api.mcp.id
  route_key          = each.value
  target             = "integrations/${aws_apigatewayv2_integration.mcp.id}"
  authorization_type = "NONE"
}
resource "aws_lambda_permission" "gateway" {
  statement_id  = "MarketplaceHttpApi"
  action        = "lambda:InvokeFunction"
  function_name = aws_lambda_function.mcp.function_name
  principal     = "apigateway.amazonaws.com"
  source_arn    = "${aws_apigatewayv2_api.mcp.execution_arn}/*/*"
}
resource "aws_cloudwatch_log_group" "gateway" {
  name              = "/personal-marketplace/gateway"
  retention_in_days = 90
  skip_destroy      = true
}
resource "aws_apigatewayv2_stage" "live" {
  api_id      = aws_apigatewayv2_api.mcp.id
  name        = "$default"
  auto_deploy = true
  default_route_settings {
    throttling_burst_limit = 10
    throttling_rate_limit  = 5
  }
  access_log_settings {
    destination_arn = aws_cloudwatch_log_group.gateway.arn
    format = jsonencode({
      request_id        = "$context.requestId", source_ip = "$context.identity.sourceIp",
      method            = "$context.httpMethod", route = "$context.routeKey", status = "$context.status",
      principal_subject = "$context.authorizer.claims.sub", integration_request_id = "$context.integration.requestId"
    })
  }
}
resource "aws_acm_certificate" "origin" {
  domain_name       = local.origin_hostname
  validation_method = "DNS"
  lifecycle { create_before_destroy = true }
}
resource "porkbun_dns_record" "origin_certificate" {
  for_each = {
    for option in aws_acm_certificate.origin.domain_validation_options : option.domain_name => {
      name = option.resource_record_name, type = option.resource_record_type, content = option.resource_record_value
    }
  }
  domain    = var.domain
  subdomain = trimsuffix(trimsuffix(each.value.name, "."), ".${var.domain}")
  type      = each.value.type
  content   = each.value.content
  ttl       = 600
  notes     = "Marketplace regional API certificate validation"
}
resource "aws_acm_certificate_validation" "origin" {
  certificate_arn         = aws_acm_certificate.origin.arn
  validation_record_fqdns = [for record in porkbun_dns_record.origin_certificate : "${record.subdomain}.${var.domain}"]
}
resource "aws_apigatewayv2_domain_name" "origin" {
  domain_name = local.origin_hostname
  domain_name_configuration {
    certificate_arn = aws_acm_certificate_validation.origin.certificate_arn
    endpoint_type   = "REGIONAL"
    security_policy = "TLS_1_2"
  }
}
resource "aws_apigatewayv2_api_mapping" "origin" {
  api_id      = aws_apigatewayv2_api.mcp.id
  domain_name = aws_apigatewayv2_domain_name.origin.id
  stage       = aws_apigatewayv2_stage.live.id
}
output "origin_url" { value = "https://${local.origin_hostname}" }
output "gateway_log_group" { value = aws_cloudwatch_log_group.gateway.name }
