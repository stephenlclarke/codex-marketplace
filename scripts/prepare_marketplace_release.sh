#!/usr/bin/env bash
# USAGE: Run from make release-prepare in the release workflow.
set -euo pipefail
git fetch origin '+refs/heads/*:refs/remotes/origin/*' --tags
source_head="$(git rev-parse origin/main)"
echo "source_head=$source_head" >> "$GITHUB_OUTPUT"
if git show-ref --verify --quiet refs/remotes/origin/release; then
  previous_source="$(python3 scripts/release_marker.py find-source --ref origin/release)"
  if [[ -z "$previous_source" ]]; then
    echo "The release branch has no valid marketplace release marker" >&2
    exit 1
  fi
  git checkout --detach origin/release
  git read-tree --reset -u "$source_head"
  python3 scripts/check_conventional_commits.py \
    "$previous_source" "$source_head" --allow-generated-release-commits
  python3 scripts/prepare_release.py \
    "$previous_source" "$source_head" --apply --tag-versions-only \
    --output /tmp/release-plan.json
else
  git checkout --detach "$source_head"
  python3 scripts/prepare_release.py --bootstrap --apply --output /tmp/release-plan.json
fi
if python3 -c 'import json; import sys; plan = json.load(open("/tmp/release-plan.json")); sys.exit(not plan["bootstrap"])' \
  || ! git diff --cached --quiet \
  || ! git diff --quiet; then
  echo "release_prepared=true" >> "$GITHUB_OUTPUT"
else
  echo "release_prepared=false" >> "$GITHUB_OUTPUT"
fi
