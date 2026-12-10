#!/usr/bin/env python3
"""Packages compiled macOS "Only My Voice" models into a pin-verified Sorello bundle.

Takes a directory holding compiled (.mlmodelc) or uncompiled (.mlpackage) Core ML models
plus the optional AS-Norm cohort, compiles any .mlpackage via `xcrun coremlcompiler compile`,
writes `<output>/<build_dir>/bundle.json` with per-file SHA-256 digests matching Sorello's
ModelFetch/ModelPin contract, and prints the exact `manifest_sha256` and `bytes`.

Optionally updates a lock file (such as `Models/voice-isolation.lock.json`) when given
`--write-lock` and a pinned HTTPS `--source` URL.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys

REQUIRED_MODELS = ("pyannote_segmentation", "speaker_encoder")
OPTIONAL_MODELS = ("MossFormer2_SS_16K",)
COHORT_FILES = ("asnorm_cohort.f32bin", "asnorm_cohort.json")
FORMAT_VERSION = "coreml-voice-isolation-v1"


def sha256_file(path: str) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def copy_or_compile_model(name: str, src_dir: str, dest_dir: str, required: bool) -> bool:
    compiled_src = os.path.join(src_dir, f"{name}.mlmodelc")
    package_src = os.path.join(src_dir, f"{name}.mlpackage")
    compiled_dest = os.path.join(dest_dir, f"{name}.mlmodelc")
    if os.path.isdir(compiled_src):
        subprocess.run(["ditto", compiled_src, compiled_dest], check=True)
        return True
    if os.path.isdir(package_src):
        subprocess.run(["xcrun", "coremlcompiler", "compile", package_src, dest_dir], check=True)
        if not os.path.isdir(compiled_dest):
            sys.exit(f"package-voice-isolation-bundle: compiling {package_src} did not produce {compiled_dest}")
        return True
    if required:
        sys.exit(f"package-voice-isolation-bundle: missing required model {name}.mlmodelc or {name}.mlpackage in {src_dir}")
    return False


def validate_and_copy_cohort(src_dir: str, dest_dir: str) -> bool:
    header_src = os.path.join(src_dir, "asnorm_cohort.json")
    binary_src = os.path.join(src_dir, "asnorm_cohort.f32bin")
    has_header = os.path.isfile(header_src)
    has_binary = os.path.isfile(binary_src)
    if not has_header and not has_binary:
        return False
    if has_header != has_binary:
        sys.exit("package-voice-isolation-bundle: cohort must include both asnorm_cohort.json and asnorm_cohort.f32bin")
    with open(header_src, encoding="utf-8") as handle:
        header = json.load(handle)
    count = header.get("count")
    dimension = header.get("dimension")
    if (
        not isinstance(count, int)
        or isinstance(count, bool)
        or not isinstance(dimension, int)
        or isinstance(dimension, bool)
        or count <= 0
        or dimension <= 0
    ):
        sys.exit("package-voice-isolation-bundle: invalid asnorm_cohort.json header")
    expected_bytes = count * dimension * 4
    actual_bytes = os.path.getsize(binary_src)
    if actual_bytes != expected_bytes:
        sys.exit(f"package-voice-isolation-bundle: cohort size {actual_bytes} != expected {expected_bytes}")
    shutil.copyfile(header_src, os.path.join(dest_dir, "asnorm_cohort.json"))
    shutil.copyfile(binary_src, os.path.join(dest_dir, "asnorm_cohort.f32bin"))
    return True


def collect_files(bundle_dir: str) -> tuple[dict[str, str], int]:
    files: dict[str, str] = {}
    total_bytes = 0
    for root, dirs, names in os.walk(bundle_dir):
        for d in list(dirs):
            if os.path.islink(os.path.join(root, d)):
                sys.exit(f"package-voice-isolation-bundle: refusing symlink directory inside bundle: {os.path.join(root, d)}")
        dirs[:] = sorted(d for d in dirs if not d.startswith("."))
        for name in sorted(names):
            if name.startswith(".") or name == "bundle.json":
                continue
            full = os.path.join(root, name)
            if os.path.islink(full):
                sys.exit(f"package-voice-isolation-bundle: refusing symlink inside bundle: {full}")
            if not os.path.isfile(full):
                continue
            rel = os.path.relpath(full, bundle_dir).replace(os.sep, "/")
            files[rel] = sha256_file(full)
            total_bytes += os.path.getsize(full)
    if not files:
        sys.exit("package-voice-isolation-bundle: no model files collected")
    return files, total_bytes


def main() -> int:
    parser = argparse.ArgumentParser(description="Package macOS voice-isolation Core ML models into a pinned Sorello bundle.")
    parser.add_argument("input_dir", help="Directory holding .mlmodelc or .mlpackage models and optional AS-Norm cohort.")
    parser.add_argument("output_dir", help="Output root directory; writes <output_dir>/<build_dir>/.")
    parser.add_argument("--build-dir", default="macos26", help="Build directory name under source (default: macos26).")
    parser.add_argument("--model", default="sorello-voice-isolation-1", help="Model identifier for manifest and lock file.")
    parser.add_argument("--min-macos", default="26.0", help="Minimum macOS version requirement (default: 26.0).")
    parser.add_argument("--without-overlap", action="store_true", help="Allow omitting optional MossFormer2_SS_16K.")
    parser.add_argument("--source", help="Pinned HTTPS base URL (e.g. https://.../resolve/<commit-sha>).")
    parser.add_argument("--write-lock", help="Path to write/update voice-isolation.lock.json (requires --source).")
    parser.add_argument("--allow-unpinned", action="store_true", help="Allow /resolve/main when writing a lock file.")
    args = parser.parse_args()

    if not os.path.isdir(args.input_dir):
        sys.exit(f"package-voice-isolation-bundle: input directory does not exist: {args.input_dir}")

    if not re.fullmatch(r"[A-Za-z0-9._-]+", args.build_dir) or args.build_dir in (".", ".."):
        sys.exit(f"package-voice-isolation-bundle: unsafe --build-dir: {args.build_dir}")
    bundle_dir = os.path.join(args.output_dir, args.build_dir)
    if os.path.exists(bundle_dir):
        shutil.rmtree(bundle_dir)
    os.makedirs(bundle_dir, exist_ok=True)

    for model_name in REQUIRED_MODELS:
        copy_or_compile_model(model_name, args.input_dir, bundle_dir, required=True)
    has_overlap = False
    for model_name in OPTIONAL_MODELS:
        has_overlap = copy_or_compile_model(model_name, args.input_dir, bundle_dir, required=not args.without_overlap)
    has_cohort = validate_and_copy_cohort(args.input_dir, bundle_dir)

    files, files_bytes = collect_files(bundle_dir)
    manifest_obj = {
        "model": args.model,
        "format": FORMAT_VERSION,
        "has_overlap_separator": has_overlap,
        "has_asnorm_cohort": has_cohort,
        "files": files,
    }
    manifest_bytes = (json.dumps(manifest_obj, indent=2, sort_keys=True) + "\n").encode("utf-8")
    manifest_path = os.path.join(bundle_dir, "bundle.json")
    with open(manifest_path, "wb") as handle:
        handle.write(manifest_bytes)

    manifest_sha256 = hashlib.sha256(manifest_bytes).hexdigest()
    total_bytes = len(manifest_bytes) + files_bytes

    if args.write_lock:
        if not args.source or not args.source.startswith("https://"):
            sys.exit("package-voice-isolation-bundle: --write-lock requires an https:// --source URL")
        if not args.allow_unpinned and not re.search(r"/resolve/[0-9a-f]{40}$", args.source.rstrip("/")):
            sys.exit("package-voice-isolation-bundle: --source must end with /resolve/<40-hex-commit-sha>")
        lock_obj = {
            "model": args.model,
            "manifest": "bundle.json",
            "source": args.source.rstrip("/"),
            "builds": [
                {
                    "directory": args.build_dir,
                    "manifest_sha256": manifest_sha256,
                    "bytes": total_bytes,
                    "requires": {"macos": args.min_macos},
                }
            ],
        }
        with open(args.write_lock, "w", encoding="utf-8") as handle:
            json.dump(lock_obj, handle, indent=2)
            handle.write("\n")

    summary = {
        "model": args.model,
        "directory": args.build_dir,
        "manifest_sha256": manifest_sha256,
        "bytes": total_bytes,
        "file_count": len(files),
        "has_overlap_separator": has_overlap,
        "has_asnorm_cohort": has_cohort,
        "output": os.path.abspath(bundle_dir),
    }
    print(json.dumps(summary, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
