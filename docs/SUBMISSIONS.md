# Submission Operations

Users submit through `submit_skill` in their MCP client. The tool checks current permission, requests missing metadata and opens one new-skill PR. It never merges or publishes. This document covers owner setup; it is not an alternate user submission route.

## Install the submission App

Keep project-managed local keys, tokens and AWS login caches under `~/.secrets`. Use mode `0700` for credential directories and `0600` for files. `MARKETPLACE_APPS.json` records the installed App IDs, installation IDs and local key filenames; it contains no key values. The submission and publisher private keys are separate files named `MARKETPLACE_SUBMISSIONS_APP_PRIVATE_KEY.pem` and `MARKETPLACE_PUBLISHER_APP_PRIVATE_KEY.pem`.

Create a private GitHub App owned by `stephenlclarke`. Disable webhooks, user authorisation and public installation. Grant repository contents read/write and pull requests read/write only; metadata read is implicit. Install it only on `stephenlclarke/codex-marketplace`. Do not grant administration, workflow, organisation or secret access. Use a dedicated App, not the owner's PAT or another project's credentials.

Record its numeric App ID and installation ID. Generate its private key through GitHub's secure setup, keep the downloaded file outside this repository and restrict it to mode `0600`. With the personal AWS profile selected, store it using:

```sh
make submission-app-store APP_ID=<app-id> INSTALLATION_ID=<installation-id> KEY_FILE=<secure-key-file>
```

The helper verifies the AWS account, validates the private key and writes one standard SSM SecureString parameter. It does not print the key or put it in command arguments, GitHub secrets, Terraform variables or state. Keep an owner-controlled recovery copy outside the repository. Rotate it through the same target when needed.

Before enabling the submission App, also configure the separate publisher identity and release protections described below. Set the `aws-deploy` environment variable `SUBMISSION_APP_ENABLED=true` only after both Apps, their restrictions and a real App-authenticated publication are verified. Deploy from `main` through the normal workflow. Lambda fetches the configuration directly from SSM into memory with its execution role. A configured but invalid App fails startup; an unconfigured deployment returns an explicit unavailable result from `submit_skill`.

## Protect the publishing identity

GitHub does not accept its built-in GitHub Actions integration as a bypass actor for this personal repository. Create a second private, owner-owned publisher App, installed only on this repository, with contents write access and no other optional permissions. Keep its key solely in the protected `marketplace-release` environment as `RELEASE_APP_PRIVATE_KEY`; configure `RELEASE_APP_ID` there. Never supply that key to the MCP runtime.

Add an update/creation restriction for `release` with only the owner and publisher App as bypass actors. Keep the existing deletion and non-fast-forward restrictions, with no publisher bypass. Add a separate creation restriction for `skill/**` and `marketplace-release/**` tags, allowing only the owner and publisher App. Keep the existing tag update/deletion restrictions; the publisher must not bypass immutability. The submission App must have no bypass in any ruleset. Verify both identities and a real publication before enabling user submissions.

## Authorise submitters

The protected `.marketplace/submitters.json` file is the live submission policy. It defaults to disabled with no grants. To admit a person, verify their Cognito subject in the configured pool, store its lowercase SHA-256 digest in `subject_sha256`, set `enabled` to true, and merge that policy change as the owner. Never use an email address or username supplied by a caller as proof of identity. This policy is separate from the Cognito reader group.

The server fetches protected `main` for each submission, including retries. Removing a digest blocks subsequent submissions without waiting for a reader token to expire. Changing this policy is a security operation. Do not let the submission App update it: the App may write proposal branches, while the owner alone may update `main`.

## Review and publish

Require code-owner approval, passing checks and owner-only updates to `main`. Only `@stephenlclarke` is a code owner. Public visitors can still comment or post reviews; those do not authorise a merge. The submission App must have no ruleset bypass. It cannot approve its own PR or merge to `main`.

Review the instructions, one-line description, shared-content acknowledgement, licence identifier, full `LICENSE`, icon and any `assets/ICON-LICENSE`. Check that the submitter has publication rights and that no personal details, credentials or confidential material are present. Secret detection is a useful check, not proof of privacy or ownership. The platform's Apache licence does not replace the skill's supplied terms.

Squash-merge an accepted PR with its Conventional Commit title. The normal Makefile-driven release workflow validates the source and generates the published catalogue, versions and immutable tags; deployment follows successful publication. Confirm the actual released skill with `list_skills` and `get_skill`. A returned PR URL alone is not publication.

Identical confirmed content from the same authenticated user uses the same proposal branch and PR. A closed or merged proposal is returned rather than silently resubmitted. A changed proposal has a different digest. Existing skills cannot be overwritten by the add-skill tool; updates and deletion remain owner-maintained operations.
