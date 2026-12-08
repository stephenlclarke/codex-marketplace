# Transitional delete/read permissions for the currently deployed EC2 resources.
# Remove after the verified Lambda cutover and legacy resource retirement.
resource "aws_iam_role_policy" "legacy_cleanup" {
  name = "marketplace-legacy-retirement"
  role = aws_iam_role.deploy.id
  policy = jsonencode({
    Version = "2012-10-17"
    Statement = [
      { Effect = "Allow", Action = ["ec2:DescribeInstances", "ec2:DescribeInstanceAttribute", "ec2:DescribeInstanceCreditSpecifications", "ec2:DescribeVolumes", "ec2:DescribeAddresses", "ec2:DescribeSecurityGroups", "ec2:DescribeSecurityGroupRules", "ec2:DescribeNetworkInterfaces", "ec2:DescribeTags"], Resource = "*", Condition = { StringEquals = { "aws:RequestedRegion" = "eu-north-1" } } },
      { Effect = "Allow", Action = "ec2:TerminateInstances", Resource = "arn:aws:ec2:eu-north-1:426770175389:instance/i-0efa8dcebdc95bbaa" },
      { Effect = "Allow", Action = ["ec2:DeleteSecurityGroup", "ec2:RevokeSecurityGroupIngress", "ec2:RevokeSecurityGroupEgress"], Resource = "arn:aws:ec2:eu-north-1:426770175389:security-group/sg-046224db80e83beb5" },
      { Effect = "Allow", Action = ["ec2:DisassociateAddress", "ec2:ReleaseAddress"], Resource = "arn:aws:ec2:eu-north-1:426770175389:elastic-ip/eipalloc-0db20780c17322a6f" },
      { Effect = "Allow", Action = ["iam:GetRole", "iam:ListRolePolicies", "iam:ListAttachedRolePolicies", "iam:ListInstanceProfilesForRole", "iam:GetRolePolicy", "iam:DeleteRolePolicy", "iam:DeleteRole"], Resource = local.instance_role },
      { Effect = "Allow", Action = "iam:DetachRolePolicy", Resource = local.instance_role, Condition = { ArnEquals = { "iam:PolicyARN" = "arn:aws:iam::aws:policy/AmazonSSMManagedInstanceCore" } } },
      { Effect = "Allow", Action = ["iam:GetInstanceProfile", "iam:RemoveRoleFromInstanceProfile", "iam:DeleteInstanceProfile"], Resource = local.profile }
    ]
  })
}
