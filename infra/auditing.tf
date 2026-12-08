resource "aws_cloudwatch_log_group" "audit" {
  name              = "/personal-marketplace/audit"
  retention_in_days = 90
  skip_destroy      = true
}
resource "aws_iam_role_policy" "runtime_audit" {
  role = aws_iam_role.runtime.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect   = "Allow"
      Action   = ["logs:CreateLogStream", "logs:DescribeLogStreams", "logs:PutLogEvents"]
      Resource = "${aws_cloudwatch_log_group.audit.arn}:*"
    }]
  })
}
resource "aws_cloudwatch_dashboard" "security" {
  dashboard_name = "personal-marketplace-security"
  dashboard_body = jsonencode({
    widgets = [{
      type = "log", x = 0, y = 0, width = 24, height = 12
      properties = {
        region = var.region
        title  = "MCP audit: verified users, tools and rejected requests"
        view   = "table"
        query  = "SOURCE '${aws_cloudwatch_log_group.audit.name}' | fields @timestamp, request_id, principal.username, principal.subject, source_ip, event, method, tool, outcome, http_status | sort @timestamp desc | limit 100"
      }
    }]
  })
}
output "audit_log_group" { value = aws_cloudwatch_log_group.audit.name }
