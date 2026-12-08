# Owner-managed permissions for identity, edge protection and append-only auditing.
# The deployment role still cannot change its own IAM role or policies.
resource "aws_iam_role_policy" "security_deploy" {
  name = "marketplace-security-provisioning"
  role = aws_iam_role.deploy.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Effect   = "Allow"
        Action   = ["cognito-idp:*"]
        Resource = "arn:aws:cognito-idp:eu-north-1:426770175389:userpool/*"
      },
      {
        Effect    = "Allow"
        Action    = ["cognito-idp:CreateUserPool", "cognito-idp:ListUserPools", "cognito-idp:DescribeUserPoolDomain"]
        Resource  = "*"
        Condition = { StringEquals = { "aws:RequestedRegion" = "eu-north-1" } }
      },
      {
        Effect   = "Allow"
        Action   = ["cloudfront:CreateDistribution", "cloudfront:CreateDistributionWithTags", "cloudfront:CreateResponseHeadersPolicy", "cloudfront:List*", "cloudfront:GetCachePolicy", "cloudfront:GetOriginRequestPolicy"]
        Resource = "*"
      },
      {
        Effect   = "Allow"
        Action   = ["cloudfront:GetDistribution", "cloudfront:GetDistributionConfig", "cloudfront:UpdateDistribution", "cloudfront:DeleteDistribution", "cloudfront:ListTagsForResource", "cloudfront:TagResource", "cloudfront:UntagResource", "cloudfront:GetResponseHeadersPolicy", "cloudfront:GetResponseHeadersPolicyConfig", "cloudfront:UpdateResponseHeadersPolicy", "cloudfront:DeleteResponseHeadersPolicy"]
        Resource = ["arn:aws:cloudfront::426770175389:distribution/*", "arn:aws:cloudfront::426770175389:response-headers-policy/*"]
      },
      {
        Effect    = "Allow"
        Action    = "cloudfront:AllowVendedLogDeliveryForResource"
        Resource  = "arn:aws:cloudfront::426770175389:distribution/*"
        Condition = { StringEquals = { "aws:ResourceTag/Project" = "personal-marketplace" } }
      },
      {
        Effect    = "Allow"
        Action    = ["wafv2:CreateWebACL", "wafv2:Get*", "wafv2:List*", "wafv2:UpdateWebACL", "wafv2:DeleteWebACL", "wafv2:TagResource", "wafv2:UntagResource", "wafv2:CheckCapacity", "wafv2:PutLoggingConfiguration", "wafv2:DeleteLoggingConfiguration"]
        Resource  = "*"
        Condition = { StringEquals = { "aws:RequestedRegion" = "us-east-1" } }
      },
      {
        Effect    = "Allow"
        Action    = ["acm:RequestCertificate", "acm:ListCertificates"]
        Resource  = "*"
        Condition = { StringEquals = { "aws:RequestedRegion" = ["eu-north-1", "us-east-1"] } }
      },
      {
        Effect   = "Allow"
        Action   = ["acm:DescribeCertificate", "acm:DeleteCertificate", "acm:AddTagsToCertificate", "acm:RemoveTagsFromCertificate", "acm:ListTagsForCertificate"]
        Resource = ["arn:aws:acm:eu-north-1:426770175389:certificate/*", "arn:aws:acm:us-east-1:426770175389:certificate/*"]
      },
      {
        Effect    = "Allow"
        Action    = ["ses:VerifyDomainIdentity", "ses:VerifyDomainDkim", "ses:VerifyEmailIdentity", "ses:GetIdentityVerificationAttributes", "ses:GetIdentityDkimAttributes"]
        Resource  = "*"
        Condition = { StringEquals = { "aws:RequestedRegion" = "eu-north-1" } }
      },
      {
        Effect   = "Allow"
        Action   = ["ses:DeleteIdentity", "ses:SetIdentityDkimEnabled"]
        Resource = "arn:aws:ses:eu-north-1:426770175389:identity/xyzzy.engineering"
      },
      {
        Effect    = "Allow"
        Action    = "iam:CreateServiceLinkedRole"
        Resource  = "arn:aws:iam::426770175389:role/aws-service-role/email.cognito-idp.amazonaws.com/AWSServiceRoleForAmazonCognitoIdpEmailService"
        Condition = { StringEquals = { "iam:AWSServiceName" = "email.cognito-idp.amazonaws.com" } }
      },
      {
        Effect   = "Deny"
        Action   = ["pricingplanmanager:CreateSubscription", "pricingplanmanager:ApprovePaidSubscription", "pricingplanmanager:UpdateSubscription", "pricingplanmanager:CancelSubscription", "freetier:UpgradeAccountPlan"]
        Resource = "*"
      },
      {
        Effect    = "Allow"
        Action    = ["logs:CreateLogGroup", "logs:DescribeLogGroups", "logs:ListTagsForResource", "logs:ListTagsLogGroup", "logs:PutRetentionPolicy", "logs:TagResource", "logs:UntagResource"]
        Resource  = "*"
        Condition = { StringEquals = { "aws:RequestedRegion" = ["eu-north-1", "us-east-1"] } }
      },
      {
        Effect    = "Allow"
        Action    = ["logs:CreateLogDelivery", "logs:DeleteLogDelivery", "logs:GetLogDelivery", "logs:ListLogDeliveries", "logs:PutResourcePolicy", "logs:DescribeResourcePolicies", "logs:DescribeLogStreams", "logs:UpdateLogDelivery", "logs:PutDeliverySource", "logs:GetDeliverySource", "logs:DeleteDeliverySource", "logs:PutDeliveryDestination", "logs:GetDeliveryDestination", "logs:DeleteDeliveryDestination", "logs:CreateDelivery", "logs:GetDelivery", "logs:DeleteDelivery", "logs:UpdateDeliveryConfiguration", "logs:DescribeDeliveries", "logs:DescribeDeliverySources", "logs:DescribeDeliveryDestinations"]
        Resource  = "*"
        Condition = { StringEquals = { "aws:RequestedRegion" = ["us-east-1", "eu-north-1"] } }
      },
      {
        Effect    = "Allow"
        Action    = "iam:CreateServiceLinkedRole"
        Resource  = "arn:aws:iam::426770175389:role/aws-service-role/wafv2.amazonaws.com/AWSServiceRoleForWAFV2Logging"
        Condition = { StringEquals = { "iam:AWSServiceName" = "wafv2.amazonaws.com" } }
      },
      {
        Effect    = "Allow"
        Action    = "iam:CreateServiceLinkedRole"
        Resource  = "arn:aws:iam::426770175389:role/aws-service-role/ops.apigateway.amazonaws.com/AWSServiceRoleForAPIGateway"
        Condition = { StringEquals = { "iam:AWSServiceName" = "ops.apigateway.amazonaws.com" } }
      },
      {
        Effect   = "Allow"
        Action   = ["cloudwatch:PutDashboard", "cloudwatch:GetDashboard", "cloudwatch:DeleteDashboards"]
        Resource = "arn:aws:cloudwatch::426770175389:dashboard/personal-marketplace-security"
      }
    ]
  })
}
