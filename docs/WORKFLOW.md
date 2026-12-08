# Release Workflow

The pipeline adapts the assisted-publishing design from the reference skills repository. Contributor source and generated release packages stay on separate branches.

## Source and checks

Canonical skill files live only in `plugins/<name>/skills/<name>/` on `main`. Contributors supply `SKILL.md`, `agents/openai.yaml`, `publisher.yaml` and any supporting files. One pull request changes one skill. CI checks Conventional Commit scope and release intent, rejects unsafe payloads and secrets, and generates an isolated candidate. The pinned CLI must discover, install and remove every candidate plugin successfully.

## Publishing

A push to `main` starts `prepare-release.yml` in the `marketplace-release` environment. New skills start at `1.0.0`. `fix` gives a patch, `feat` gives a minor release and a breaking change gives a major release. CI generates portable and compatibility manifests, the marketplace index and confirmed retirement records. It validates and install-tests the complete result before one atomic push advances `release` and creates annotated `skill/<name>/v<version>` tags.

`marketplace-release/<source-commit>` records the completed source commit. Retries use this marker and existing immutable skill tags. A non-skill change refreshes the release snapshot without changing skill versions. Restored identifiers continue from their highest existing version.

Publishing runs in the protected `marketplace-release` environment. Before submissions are enabled, configure a dedicated publisher App with contents write access and bypass rights limited to updating `release` and creating release tags. Store its ID as `RELEASE_APP_ID` and its key as environment secret `RELEASE_APP_PRIVATE_KEY`. It must be a different App from the runtime submission App. Until that setup is complete, the existing workflow-token publisher supports the deployment with submissions disabled. Never enable runtime GitHub writes while `release` or tag creation remains open to the submission App.

## Retire and restore

Delete a skill in its own breaking-change pull request. CI removes its entry, retains the immutable tags and generates the retirement record. Consumers never infer retirement from a missing file alone. The synchroniser blocks downgrades, preserves disabled plugins and requires reliable installation state.

For rollback, run `rollback.yml` with a known-good skill tag and reason. It checks the tag and records the reference. Restore the tagged canonical source through a new pull request. Rollback never rewrites a release tag or bypasses normal versioning.

## Initial repository settings

The repository is public. Use `main` as its default branch and squash pull requests with their Conventional Commit title. Limit the `marketplace-release` environment to `main`. Do not enable an App-only release restriction until the App is configured; it would prevent the initial publisher from working.

CodeQL runs only for public repositories or when `CODEQL_ENABLED=true` confirms an enabled private-repository Code Security entitlement. A private copy still runs payload checks, the secret scan, dependency audit at installation and the full test suite. CodeQL is active for this public repository.
