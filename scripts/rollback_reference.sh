#!/usr/bin/env bash
# USAGE: Run from make rollback-reference with SKILL_TAG and REASON set.
set -euo pipefail
git fetch --tags --force
if [[ ! "$SKILL_TAG" =~ ^skill/[a-z0-9]+(-[a-z0-9]+)*/v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
  printf 'Invalid skill release tag: %s\n' "$SKILL_TAG" >&2
  exit 1
fi
skill_id="${SKILL_TAG#skill/}"
skill_id="${skill_id%/v*}"
git rev-parse --verify "refs/tags/$SKILL_TAG^{commit}"
git cat-file -e "$SKILL_TAG:plugins/$skill_id/skills/$skill_id/SKILL.md"
{
  printf '## Skill rollback reference\n\n'
  printf -- "- Tag: \`%s\`\n" "$SKILL_TAG"
  printf -- "- Commit: \`%s\`\n" "$(git rev-list -n 1 "$SKILL_TAG")"
  printf -- '- Reason: %s\n' "$REASON"
} >> "$GITHUB_STEP_SUMMARY"
