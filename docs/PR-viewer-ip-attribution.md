# fix(server): use the gateway client address for audit and IP limits

Use the verified HTTP API source address directly instead of selecting an address from the forwarding chain. Logs and application IP counters now share the viewer address. Keep the existing origin secret and API/account checks.

Regression checks cover IPv4, IPv6, missing and forged forwarding headers, invalid context addresses, the 600-request IP limit and a separate client behind the same edge. Update the operator security and hosting notes. Compare live application and gateway records by request ID after deployment.
