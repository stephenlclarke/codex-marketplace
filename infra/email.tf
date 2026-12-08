# Email OTP requires a verified SES sender, even for the first passkey sign-in.
# The account remains in the SES sandbox; recipients must be verified separately.
resource "aws_ses_domain_identity" "login" {
  domain = var.domain
}
resource "porkbun_dns_record" "email_verification" {
  domain    = var.domain
  subdomain = "_amazonses"
  type      = "TXT"
  content   = aws_ses_domain_identity.login.verification_token
  ttl       = 600
  notes     = "Marketplace transactional email domain verification"
}
resource "aws_ses_domain_dkim" "login" {
  domain = aws_ses_domain_identity.login.domain
}
resource "porkbun_dns_record" "email_dkim" {
  count     = 3
  domain    = var.domain
  subdomain = "${aws_ses_domain_dkim.login.dkim_tokens[count.index]}._domainkey"
  type      = "CNAME"
  content   = "${aws_ses_domain_dkim.login.dkim_tokens[count.index]}.dkim.amazonses.com"
  ttl       = 600
  notes     = "Marketplace transactional email signing"
}
resource "aws_ses_domain_identity_verification" "login" {
  domain     = aws_ses_domain_identity.login.domain
  depends_on = [porkbun_dns_record.email_verification, porkbun_dns_record.email_dkim]
  timeouts { create = "15m" }
}

# The recipient verifies ownership through SES; no code or link is stored here.
resource "aws_ses_email_identity" "owner" {
  email = var.owner_email
}
