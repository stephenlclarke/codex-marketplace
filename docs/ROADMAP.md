# Next Steps

The active scope is recorded in [the shared marketplace specification](SPECIFICATION.md). It includes individual sign-in, passkeys, stateless Rust MCP, auditing, edge controls, a shared skill gallery and owner-reviewed submissions. There is one public repository and no personal marketplace.

`submit_skill` checks the current owner-managed allowlist independently of reader authentication. The GitHub App is restricted to proposals in this repository. Until its credentials are installed, the tool explicitly returns unavailable. Initial passkey enrolment, App installation and each client's exact OAuth callback must be verified before claiming a working user submission.

Submissions provide canonical instructions, a one-line description, a full skill licence and an icon. Missing metadata is requested before Git writes. Only shared content is supported. Registration and submission instructions warn against personal details, credentials and confidential material. The server writes only one skill directory; it cannot merge or publish.

Scheduled skill execution and Bedrock remain out of scope.
