#!/usr/bin/env bash
# Runs the lint in check-rules.py, after the lint's own cases. Needs Python 3.11 or later.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
python3 -I "$here/check-rules.py" --self-test
python3 -I "$here/check-rules.py"
