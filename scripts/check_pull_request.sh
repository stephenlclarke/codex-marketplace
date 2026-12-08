#!/usr/bin/env bash
# USAGE: Run from make pr-check with BASE, HEAD and PR_TITLE set.
set -euo pipefail
bootstrap_argument=""
if ! git cat-file -e "$BASE:scripts/native_marketplace.py" 2>/dev/null; then
  bootstrap_argument="--allow-generated-bootstrap"
fi
python3 scripts/check_conventional_commits.py \
  "$BASE" \
  "$HEAD" \
  --pull-request-title "$PR_TITLE" \
  $bootstrap_argument
