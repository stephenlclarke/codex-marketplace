# fix(docs): avoid duplicate marketplace resource binding

Remove the redundant resource override from the Codex configuration example and describe the observed Cognito rejection. Resource discovery still binds the access token to the marketplace. The callback and authentication checks remain unchanged.

Validation: the original native-client login reproduced the invalid_target rejection. With one resource indicator, the bundled Codex CLI 0.177.4 completed OAuth login and reports o_auth for the enabled server. make check passed, including both catalogue skills, measured coverage, audits and isolated installation/removal.
