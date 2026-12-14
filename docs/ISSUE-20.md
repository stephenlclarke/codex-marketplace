# Viewer address replaced by an edge address

The Lambda adapter skips the client address in the verified API Gateway context and selects another address from X-Forwarded-For. Live health probes with forged forwarding headers reproduce application audit records containing a CloudFront edge address while API Gateway records the actual viewer. This also groups application IP counters by the wrong address.

Use the configured API/account context as the source for both audit and rate limiting. Keep origin validation and fail closed when the context address is missing or invalid. Do not trust caller forwarding headers.

Tracking: [PR #20](https://github.com/stephenlclarke/codex-marketplace/pull/20). Historical records cannot be corrected from the application source address alone; retain API Gateway and edge logs for comparison.
