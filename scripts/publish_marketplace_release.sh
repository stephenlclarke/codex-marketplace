#!/usr/bin/env bash
# USAGE: Run from make release-publish with SOURCE_HEAD set by the release workflow.
set -euo pipefail
git config user.name "github-actions[bot]"
git config user.email "41898282+github-actions[bot]@users.noreply.github.com"
git add -A
if ! git diff --cached --quiet; then
  git commit -m "chore(release): publish generated plugins"
elif python3 -c 'import json; import sys; sys.exit(not json.load(open("/tmp/release-plan.json"))["bootstrap"])'; then
  git commit --allow-empty -m "chore(release): publish generated plugins"
fi
python3 scripts/create_skill_tags.py /tmp/release-plan.json --output /tmp/skill-tags.txt
python3 scripts/release_marker.py create "$SOURCE_HEAD"
git push --atomic origin HEAD:refs/heads/release --follow-tags
