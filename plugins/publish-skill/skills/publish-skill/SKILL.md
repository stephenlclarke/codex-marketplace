---
name: publish-skill
description: Prepare and submit a reusable AWS or general-purpose workflow to this personal marketplace when the user asks to publish a skill.
---

# Publish a Skill

Turn the current chat's checked result into a focused, reusable skill. Use the user's corrections and preserve exact technical terms. Keep company-specific content, credentials and private incident evidence out of the package.

1. Inspect the current repository, branch, remote and local changes. The source repository is `stephenlclarke/codex-marketplace`; start a clean branch from current `main` and preserve unrelated work.
2. Use `make new-skill NAME=<name>` to create `plugins/<name>/skills/<name>/`. Complete the instructions, `agents/openai.yaml` and `publisher.yaml`. Put supporting files within that skill directory. Do not edit generated manifests or catalogue entries.
3. State what the skill does, when to use it, its required inputs, its allowed actions and how to verify the result. AWS access must use the user's selected account and role. Read-only work does not authorise deployment or IAM changes.
4. Remove customer details, internal URLs and organisation-specific defaults. Reference supported public tools and documentation. Do not copy tokens or credentials into files or examples.
5. Run `make check`. Fix validation failures before preparing the submission. Each pull request changes one skill. Use `feat(<name>): ...` for new behaviour, `fix(<name>): ...` for a correction, or a breaking-change marker for incompatible changes.
6. Commit the change and open a pull request when the user has asked to submit or publish it. Report its exact link and validation results. A publishing request does not authorise merging or changing installed skills.
7. After an authorised merge, check the release workflow, the generated `release` branch and the immutable `skill/<name>/v<version>` tag. Report source submission and verified publication as separate states.
