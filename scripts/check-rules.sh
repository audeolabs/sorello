#!/usr/bin/env bash
# Runs the lint in check-rules.py, after the lint's own regression cases.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
python3 "$here/check-rules.py" --self-test
python3 "$here/check-rules.py"
# The release notes' regression cases (ARCHITECTURE.md, section 10, "Release notes").
python3 "$here/release-notes.py" --self-test
