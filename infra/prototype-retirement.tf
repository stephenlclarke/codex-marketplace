# Retain the disposable prototype and its package until Lambda verification passes.
# These exact resources are retired separately after the verified deployment.
removed {
  from = aws_instance.server
  lifecycle { destroy = false }
}
removed {
  from = aws_eip.server
  lifecycle { destroy = false }
}
removed {
  from = aws_security_group.server
  lifecycle { destroy = false }
}
removed {
  from = aws_vpc_security_group_ingress_rule.https
  lifecycle { destroy = false }
}
removed {
  from = aws_vpc_security_group_ingress_rule.acme
  lifecycle { destroy = false }
}
removed {
  from = aws_iam_role.instance
  lifecycle { destroy = false }
}
removed {
  from = aws_iam_role_policy_attachment.ssm
  lifecycle { destroy = false }
}
removed {
  from = aws_iam_role_policy.artifacts
  lifecycle { destroy = false }
}
removed {
  from = aws_iam_instance_profile.instance
  lifecycle { destroy = false }
}
removed {
  from = aws_iam_role_policy.audit
  lifecycle { destroy = false }
}
removed {
  from = aws_s3_object.server
  lifecycle { destroy = false }
}
