#!/usr/bin/env python3
"""Runs Rune's own pin check (ruling B4) on this workspace: every Rune line names one URL and revision, the workspace
patches exactly Rune's list, and Cargo.lock resolves Rune to one commit.

Rune ships the check as scripts/check_rune_pins.py and asks apps to run it with Rune's root Cargo.toml at the pinned
revision. Both are in the checkout Cargo already fetched, which `cargo metadata` names, so nothing is copied into this
repository and nothing is downloaded. Run from windows/ with python3 -I (Python 3.11 or later).
"""
import json
import os
import subprocess
import sys

RUNE_URL = "https://github.com/anomalyco/rune"


def main():
    # One Windows target is enough to find Rune, and needs only what a Windows build has fetched.
    metadata = subprocess.run(["cargo", "metadata", "--format-version", "1", "--offline", "--filter-platform",
                               "aarch64-pc-windows-gnullvm"], capture_output=True, text=True)
    if metadata.returncode != 0:
        raise SystemExit("check-rune-pins: cargo metadata failed (fetch the dependencies first):\n" + metadata.stderr)
    packages = json.loads(metadata.stdout)["packages"]
    rune = [p for p in packages if p["name"] == "rune" and (p.get("source") or "").startswith("git+" + RUNE_URL)]
    if len(rune) != 1:
        raise SystemExit("check-rune-pins: expected one Rune package from %s, found %d" % (RUNE_URL, len(rune)))
    checkout = os.path.dirname(rune[0]["manifest_path"])
    while not os.path.isfile(os.path.join(checkout, "scripts", "check_rune_pins.py")):
        parent = os.path.dirname(checkout)
        if parent == checkout:
            raise SystemExit("check-rune-pins: Rune's checkout has no scripts/check_rune_pins.py")
        checkout = parent
    command = [sys.executable, "-I", os.path.join(checkout, "scripts", "check_rune_pins.py"),
               "--rune-manifest", os.path.join(checkout, "Cargo.toml"), "--manifest", "Cargo.toml",
               "--lock", "Cargo.lock"]
    return subprocess.run(command).returncode


if __name__ == "__main__":
    sys.exit(main())
