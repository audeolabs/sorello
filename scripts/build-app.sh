#!/usr/bin/env bash
# Assembles and signs the app bundle and its sorello command (ARCHITECTURE.md, section 10).
#   CHANNEL               dev, nightly or release: which identity from Config/identity.conf (default dev)
#   ARCHS                 the executable's architectures, arm64 and/or x86_64, separated by spaces. Default: this
#                         Mac's for dev, both (universal) for nightly and release
#   BUILD_NUMBER          the bundle's build number, one to three whole numbers separated by dots. Default: BUILD
#                         in Config/identity.conf
#   SORELLO_MODEL_DIR     a local copy of a build the pin lists, for an app that carries the model and never
#                         downloads it. Without it the app downloads its model when it is set up
#   SORELLO_BUNDLE_VOICE_MODELS_DIR
#                         dev builds only: local directory of compiled voice-isolation models to bundle for offline
#                         development testing. Rejected on nightly and release builds
#   CODESIGN_IDENTITY     default "-" (ad hoc). A signature made with a certificate carries Apple's timestamp,
#                         which is fetched from Apple while signing. Sparkle's framework, its installer and its
#                         helper app are signed with the same identity, inside out, before the app
#   BUILD_DIR             default build
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck disable=SC1091
source Config/identity.conf

CHANNEL=${CHANNEL:-dev}
# A nightly follows the nightly feed and a release the release feed; a development build has none, and so no updater.
case "$CHANNEL" in
  dev) NAME=$DEV_NAME; BUNDLE_ID=$DEV_BUNDLE_ID; FEED="" ;;
  nightly) NAME=$NIGHTLY_NAME; BUNDLE_ID=$NIGHTLY_BUNDLE_ID; FEED=$NIGHTLY_FEED ;;
  release) NAME=$RELEASE_NAME; BUNDLE_ID=$RELEASE_BUNDLE_ID; FEED=$RELEASE_FEED ;;
  *) echo "build-app: CHANNEL must be dev, nightly or release" >&2; exit 64 ;;
esac
# The build number a bundle may carry: the system compares it as up to three whole numbers.
BUILD=${BUILD_NUMBER:-$BUILD}
if ! [[ "$BUILD" =~ ^[0-9]+(\.[0-9]+){0,2}$ ]]; then
  echo "build-app: BUILD_NUMBER must be one to three whole numbers separated by dots, not $BUILD" >&2
  exit 64
fi
# This Mac's architecture is its hardware's, which a shell running under Rosetta would misreport through uname.
if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then NATIVE=arm64; else NATIVE=x86_64; fi
if [ "$CHANNEL" = dev ]; then DEFAULT_ARCHS=$NATIVE; else DEFAULT_ARCHS="arm64 x86_64"; fi
# The words of ARCHS, however they are separated, each checked and then held between single spaces.
REQUESTED=" "
for arch in ${ARCHS:-$DEFAULT_ARCHS}; do
  case "$arch" in
    arm64|x86_64) REQUESTED="$REQUESTED$arch " ;;
    *) echo "build-app: ARCHS may name only arm64 and x86_64, not $arch" >&2; exit 64 ;;
  esac
done
# Each architecture once, in a fixed order, so the check at the end compares like with like.
WANTED=""
for arch in arm64 x86_64; do
  case "$REQUESTED" in *" $arch "*) WANTED="${WANTED:+$WANTED }$arch" ;; esac
done
[ -n "$WANTED" ] || { echo "build-app: ARCHS names no architecture" >&2; exit 64; }
# A feed is fetched over HTTPS only, and what it offers is installed only if it verifies against the key, so a feed
# without a well-formed key is not a feed (ARCHITECTURE.md, section 6, "Updates").
if [ -n "$FEED" ]; then
  case "$FEED" in
    https://*) ;;
    *) echo "build-app: the $CHANNEL feed must be an https address" >&2; exit 64 ;;
  esac
  /usr/bin/python3 -c 'import base64, sys; sys.exit(len(base64.b64decode(sys.argv[1], validate=True)) != 32)' \
      "$UPDATE_PUBLIC_KEY" 2>/dev/null \
    || { echo "build-app: UPDATE_PUBLIC_KEY must be an Ed25519 public key, 32 bytes in base64" >&2; exit 64; }
fi
BUILD_DIR=${BUILD_DIR:-build}
CODESIGN_IDENTITY=${CODESIGN_IDENTITY:--}
APP="$BUILD_DIR/$NAME.app"

# The pins ship in every Mac app: model.lock.json for the standard speech model, and voice-isolation.lock.json for the
# optional Labs "Only my voice" download (Mac-only, never in the standard download bundle or iPhone app).
/usr/bin/python3 - Models/model.lock.json Models/voice-isolation.lock.json <<'PY'
import json, re, sys

for path in sys.argv[1:]:
    try:
        pin = json.load(open(path))
        builds = pin["builds"]
        assert isinstance(pin["model"], str) and pin["source"].startswith("https://") and isinstance(builds, list)
        assert re.search(r"/resolve/[0-9a-f]{40}$", pin["source"].rstrip("/"))
        for build in builds:
            assert re.fullmatch(r"[0-9a-f]{64}", build["manifest_sha256"]) and isinstance(build["requires"], dict)
            assert isinstance(build["bytes"], int) and not isinstance(build["bytes"], bool) and build["bytes"] > 0
            if path.endswith("voice-isolation.lock.json"):
                assert "ios" not in build["requires"]
    except (OSError, ValueError, KeyError, TypeError, AssertionError):
        sys.exit(f"build-app: {path} is not a pin the app can read")
PY

# One build per architecture of the app and of the command, each joined into one executable. Every --arch build writes
# to the same products directory, so each slice is copied out before the next one is built. SwiftPM puts Sparkle's
# framework, which is already universal, beside each slice; the first one's is kept. The slices' names differ by more
# than case: on a disk that ignores case, "Sorello-arm64" and "sorello-arm64" are one file.
SLICES=$(mktemp -d "${TMPDIR:-/tmp}/sorello-slices.XXXXXX")
trap 'rm -rf "$SLICES"' EXIT
set --
COMMANDS=()
for arch in $WANTED; do
  swift build -c release --arch "$arch" --product Sorello
  swift build -c release --arch "$arch" --product sorello-command
  PRODUCTS=$(swift build -c release --arch "$arch" --show-bin-path)
  cp "$PRODUCTS/Sorello" "$SLICES/Sorello-$arch"
  cp "$PRODUCTS/sorello-command" "$SLICES/command-$arch"
  [ -d "$SLICES/Sparkle.framework" ] || ditto "$PRODUCTS/Sparkle.framework" "$SLICES/Sparkle.framework"
  set -- "$@" "$SLICES/Sorello-$arch"
  COMMANDS+=("$SLICES/command-$arch")
done

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Helpers" "$APP/Contents/Resources" "$APP/Contents/Frameworks"
if [ $# -eq 1 ]; then
  cp "$1" "$APP/Contents/MacOS/Sorello"
else
  lipo -create -output "$APP/Contents/MacOS/Sorello" "$@"
fi
# The command is in Helpers, not MacOS, where "sorello" and "Sorello" would be one name on a disk that ignores case.
COMMAND="$APP/Contents/Helpers/sorello"
if [ ${#COMMANDS[@]} -eq 1 ]; then
  cp "${COMMANDS[0]}" "$COMMAND"
else
  lipo -create -output "$COMMAND" "${COMMANDS[@]}"
fi
if cmp -s "$APP/Contents/MacOS/Sorello" "$COMMAND"; then
  echo "build-app: the app's executable is the sorello command" >&2
  exit 1
fi
# The executable links Sparkle and finds it in the app's Frameworks directory.
install_name_tool -add_rpath @executable_path/../Frameworks "$APP/Contents/MacOS/Sorello"

# Sparkle's framework, without what an app that is not sandboxed never runs or reads: its XPC services (Sparkle's
# documentation, "Removing XPC Services"), and the headers and module maps that only a compiler reads. Symbolic links
# are kept, as a framework needs them.
SPARKLE="$APP/Contents/Frameworks/Sparkle.framework"
ditto "$SLICES/Sparkle.framework" "$SPARKLE"
rm -rf "$SPARKLE/XPCServices" "$SPARKLE/Versions/B/XPCServices" "$SPARKLE/Headers" "$SPARKLE/Versions/B/Headers" \
       "$SPARKLE/PrivateHeaders" "$SPARKLE/Versions/B/PrivateHeaders" "$SPARKLE/Modules" "$SPARKLE/Versions/B/Modules"

sed -e "s|__NAME__|$NAME|g" -e "s|__BUNDLE_ID__|$BUNDLE_ID|g" -e "s|__VERSION__|$VERSION|g" \
    -e "s|__BUILD__|$BUILD|g" -e "s|__MINIMUM_SYSTEM__|$MINIMUM_SYSTEM|g" -e "s|__COPYRIGHT__|$COPYRIGHT|g" \
    Config/Info.plist > "$APP/Contents/Info.plist"
# A build with a feed checks it once a day without asking whether it may, never sends a system profile, verifies an
# update's signature before it opens it, and installs nothing by itself until the user says so in Sparkle's window.
# Sparkle's window shows no release notes: a page rendered there, even while the window is hidden, could open a
# browser by itself.
# A build without one has none of these keys, and no updater.
if [ -n "$FEED" ]; then
  INFO="$APP/Contents/Info.plist"
  plutil -insert SUFeedURL -string "$FEED" "$INFO"
  plutil -insert SUPublicEDKey -string "$UPDATE_PUBLIC_KEY" "$INFO"
  plutil -insert SUEnableAutomaticChecks -bool YES "$INFO"
  plutil -insert SUScheduledCheckInterval -integer 86400 "$INFO"
  plutil -insert SUAutomaticallyUpdate -bool NO "$INFO"
  plutil -insert SUVerifyUpdateBeforeExtraction -bool YES "$INFO"
  plutil -insert SUShowReleaseNotes -bool NO "$INFO"
fi
plutil -lint "$APP/Contents/Info.plist" > /dev/null

cp -R Resources/Fonts "$APP/Contents/Resources/Fonts"
cp ThirdPartyNotices.md "$APP/Contents/Resources/"
# A nightly carries the icon with stars, so it is told from a release at a glance (ARCHITECTURE.md, section 8).
if [ "$CHANNEL" = nightly ]; then ICON=Resources/AppIcon-Nightly.icns; else ICON=Resources/AppIcon.icns; fi
cp "$ICON" "$APP/Contents/Resources/AppIcon.icns"

cp Models/model.lock.json "$APP/Contents/Resources/model.lock.json"
cp -R Resources/ModelNotices "$APP/Contents/Resources/ModelNotices"
cp Models/voice-isolation.lock.json "$APP/Contents/Resources/voice-isolation.lock.json"
cp -R Resources/VoiceIsolationNotices "$APP/Contents/Resources/VoiceIsolationNotices"

if [ -n "${SORELLO_MODEL_DIR:-}" ]; then
  MODEL="$APP/Contents/Resources/Model"
  mkdir -p "$MODEL"
  # The copy must be a build the pin lists. Only the files its manifest lists are copied, each checked against its
  # hash first: the directory may hold others the app never loads, and an app must not carry a file it will refuse.
  /usr/bin/python3 - Models/model.lock.json "$SORELLO_MODEL_DIR" "$MODEL" <<'PY'
import hashlib, json, os, shutil, sys

pin, source, destination = sys.argv[1:4]

def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()

manifest = os.path.join(source, "bundle.json")
if not os.path.isfile(manifest):
    sys.exit("build-app: no bundle.json in SORELLO_MODEL_DIR")
if sha256(manifest) not in [build["manifest_sha256"] for build in json.load(open(pin))["builds"]]:
    sys.exit("build-app: the model in SORELLO_MODEL_DIR is not a build Models/model.lock.json lists")
shutil.copyfile(manifest, os.path.join(destination, "bundle.json"))
for name, expected in json.load(open(manifest))["files"].items():
    parts = name.split("/")
    if os.path.isabs(name) or "\\" in name or any(part in ("", ".", "..") for part in parts):
        sys.exit(f"build-app: the model manifest names a path outside the bundle: {name}")
    path = os.path.join(source, name)
    if sha256(path) != expected:
        sys.exit(f"build-app: {name} does not match the model manifest")
    target = os.path.join(destination, name)
    os.makedirs(os.path.dirname(target), exist_ok=True)
    shutil.copyfile(path, target)
PY
else
  echo "build-app: the app downloads its model when it is set up" >&2
fi

if [ -n "${SORELLO_BUNDLE_VOICE_MODELS_DIR:-}" ]; then
  [ "$CHANNEL" = dev ] || { echo "build-app: SORELLO_BUNDLE_VOICE_MODELS_DIR is allowed only for CHANNEL=dev" >&2; exit 64; }
  [ -d "$SORELLO_BUNDLE_VOICE_MODELS_DIR" ] || { echo "build-app: SORELLO_BUNDLE_VOICE_MODELS_DIR is not a directory" >&2; exit 64; }
  VI_DEST="$APP/Contents/Resources/VoiceIsolationModels"
  mkdir -p "$VI_DEST"
  for item in "$SORELLO_BUNDLE_VOICE_MODELS_DIR"/*; do
    [ -e "$item" ] || continue
    base="$(basename "$item")"
    case "$base" in
      *.mlmodelc) ditto "$item" "$VI_DEST/$base" ;;
      *.mlpackage)
        [ -d "$SORELLO_BUNDLE_VOICE_MODELS_DIR/${base%.mlpackage}.mlmodelc" ] \
          || xcrun coremlcompiler compile "$item" "$VI_DEST" > /dev/null
        ;;
      asnorm_cohort.f32bin|asnorm_cohort.json) cp "$item" "$VI_DEST/$base" ;;
    esac
  done
  for required in pyannote_segmentation.mlmodelc speaker_encoder.mlmodelc; do
    [ -d "$VI_DEST/$required" ] || { echo "build-app: missing required voice model $required in $SORELLO_BUNDLE_VOICE_MODELS_DIR" >&2; exit 64; }
  done
  echo "build-app: carried compiled experimental voice isolation models from $SORELLO_BUNDLE_VOICE_MODELS_DIR" >&2
fi

# A certificate's signature carries Apple's timestamp: Apple notarizes nothing without one. An ad hoc signature has
# no certificate for a timestamp to vouch for.
if [ "$CODESIGN_IDENTITY" = "-" ]; then TIMESTAMP=--timestamp=none; else TIMESTAMP=--timestamp; fi
# The hardened runtime loads only libraries signed by Apple or by the app's own team, and an ad hoc signature has no
# team, so an ad hoc app could not load its own copy of Sparkle. An ad hoc build alone is allowed to; a build signed
# with a certificate keeps library validation and gets no extra entitlement.
ENTITLEMENTS=Config/Sorello.entitlements
if [ "$CODESIGN_IDENTITY" = "-" ]; then
  ENTITLEMENTS="$SLICES/Sorello.entitlements"
  cp Config/Sorello.entitlements "$ENTITLEMENTS"
  /usr/libexec/PlistBuddy -c "Add :com.apple.security.cs.disable-library-validation bool true" "$ENTITLEMENTS"
fi
# Inside out, as Sparkle's documentation signs it by hand: its installer, its helper app, the framework, then the
# app. Each with the app's identity, the hardened runtime and the timestamp, and none with an entitlement.
for code in "$SPARKLE/Versions/B/Autoupdate" "$SPARKLE/Versions/B/Updater.app" "$SPARKLE"; do
  codesign --force --options runtime "$TIMESTAMP" --sign "$CODESIGN_IDENTITY" "$code"
done
# The command too, before the app whose signature seals it: the same identity, runtime and timestamp, an identifier of
# its own, and no entitlement.
codesign --force --options runtime "$TIMESTAMP" --identifier "$BUNDLE_ID.command" --sign "$CODESIGN_IDENTITY" \
    "$COMMAND"
codesign --force --options runtime "$TIMESTAMP" --sign "$CODESIGN_IDENTITY" \
    --entitlements "$ENTITLEMENTS" "$APP"
codesign --verify --deep --strict "$APP"

# The executable that was signed holds exactly the architectures asked for, or there is no app. Sorted, the list
# reads in the same order as WANTED.
PACKAGED=$(lipo -archs "$APP/Contents/MacOS/Sorello" | tr ' ' '\n' | sort | paste -sd ' ' -)
if [ "$PACKAGED" != "$WANTED" ]; then
  echo "build-app: the executable holds $PACKAGED, not $WANTED" >&2
  rm -rf "$APP"
  exit 1
fi
# So does the command, and it was signed as the command: its identifier, and the hardened runtime.
PACKAGED=$(lipo -archs "$COMMAND" | tr ' ' '\n' | sort | paste -sd ' ' -)
if [ "$PACKAGED" != "$WANTED" ]; then
  echo "build-app: the sorello command holds $PACKAGED, not $WANTED" >&2
  rm -rf "$APP"
  exit 1
fi
SIGNED=$(codesign --display --verbose "$COMMAND" 2>&1)
if ! grep -qxF "Identifier=$BUNDLE_ID.command" <<< "$SIGNED" || ! grep -q "flags=.*runtime" <<< "$SIGNED"; then
  echo "build-app: the sorello command is not signed as $BUNDLE_ID.command with the hardened runtime" >&2
  rm -rf "$APP"
  exit 1
fi
# Sparkle runs in every architecture the executable does.
for code in "$SPARKLE/Versions/B/Sparkle" "$SPARKLE/Versions/B/Autoupdate" "$SPARKLE/Versions/B/Updater.app/Contents/MacOS/Updater"; do
  for arch in $WANTED; do
    if ! lipo -archs "$code" | tr ' ' '\n' | grep -qx "$arch"; then
      echo "build-app: ${code#"$APP/"} has no $arch" >&2
      rm -rf "$APP"
      exit 1
    fi
  done
done
echo "build-app: $NAME for $WANTED" >&2
echo "$APP"
