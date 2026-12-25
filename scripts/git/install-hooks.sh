#!/bin/sh
# Install local git hooks from scripts/git (doc 06, section 1.6).
set -eu
cd "$(git rev-parse --show-toplevel)"
git config core.hooksPath scripts/git
chmod +x scripts/git/commit-msg scripts/git/pre-commit
echo "hooks installed: core.hooksPath=scripts/git"
