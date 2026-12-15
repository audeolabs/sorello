#!/bin/sh
# Run from iOS/. Exercise the App Store build's commit and the upload script
# with a synthetic IPA and a local bare origin. No signing or Apple account.
set -eu
work=$(mktemp -d "${TMPDIR:-/tmp}/sorello-upload-test.XXXXXX")
trap 'rm -rf "$work"' EXIT
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR MAKEFLAGS MAKEOVERRIDES
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_ALLOW_PROTOCOL=file
git init --quiet --bare "$work/origin.git"
git init --quiet -b main "$work/repo"
mkdir -p "$work/repo/iOS/App" "$work/repo/iOS/scripts" "$work/repo/Sources/TextRules"
cp Makefile "$work/repo/iOS/"
cp scripts/upload-provenance.sh "$work/repo/iOS/scripts/"
cd "$work/repo"
git config user.name Test
git config user.email test@example.invalid
git remote add origin ../origin.git
echo 'build/' > .gitignore
mkdir -p iOS/Resources Resources/Fonts Sources/SorelloUI/Screens
mkdir -p Sources/DesignCore Sources/SorelloUI/Pill
touch Sources/DesignCore/SpeakingRibbon.swift Sources/SorelloUI/Pill/RibbonDrawing.swift
touch iOS/Resources/AppIcon-Source.png Resources/Fonts/Urbanist-Medium.ttf Resources/Fonts/Urbanist-OFL.txt
touch Package.swift Package.resolved iOS/App/Main.swift Sources/TextRules/Rule.swift Sources/SorelloUI/Screens/SetupArtwork.swift
git add .
git commit -qm first
first=$(git rev-parse HEAD)
git commit -qm second --allow-empty
head=$(git rev-parse HEAD)
git push -q --no-follow-tags origin HEAD:refs/heads/upload
cd iOS

fail() { echo "upload provenance test: $*" >&2; exit 1; }
state() {
    # This small fixture has no Live Activity or intent sources.
    env -i PATH="$PATH" HOME="$HOME" GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 \
        make -s -f Makefile -f - CHANNEL=appstore PLATFORM=device ACTIVITY_ATTRIBUTES_SOURCES= \
        INTENT_SOURCES= ACTIVITY_KEYBOARDCORE_SOURCES= source-state <<'MAKE'
source-state:
	@echo "$(SOURCE_STATE)"
MAKE
}
[ "$(state)" = "$head" ] || fail "clean build did not name HEAD"
artwork=../Sources/SorelloUI/Screens/SetupArtwork.swift
echo '// edited' > "$artwork"
[ "$(state)" = "$head-dirty" ] || fail "changed shared setup artwork looked clean"
: > "$artwork"
[ "$(state)" = "$head" ] || fail "restored shared setup artwork looked dirty"
for dir in App ../Sources/TextRules; do
    mkdir -p "$dir/build"
    touch "$dir/build/Ignored.swift"
    [ "$(state)" = "$head-dirty" ] || fail "ignored Swift source in $dir looked clean"
    rm "$dir/build/Ignored.swift"
done

mkdir -p "$work/Payload/Sorello.app"
info="$work/Payload/Sorello.app/Info.plist"
plutil -create xml1 "$info"
plutil -insert CFBundleShortVersionString -string 1.0 "$info"
plutil -insert CFBundleVersion -string 42 "$info"
plutil -insert SorelloSourceCommit -string "$head" "$info"
(cd "$work" && zip -q test.ipa Payload/Sorello.app/Info.plist)
upload() { sh scripts/upload-provenance.sh "$1" "$work/test.ipa"; }
tag=ios-v1.0-42
git config fetch.pruneTags true
git config --add remote.origin.fetch '+refs/tags/*:refs/tags/*'
git config push.followTags true
git config remote.origin.push 'refs/tags/*:refs/tags/archive/*'
git update-ref refs/remotes/origin/pr/42 "$head"
git tag -a -m private private "$first"
git tag "$tag" "$first"
if upload check 2>/dev/null; then fail "accepted a conflicting local tag"; fi
[ "$(git rev-parse "refs/tags/$tag")" = "$first" ] || fail "check changed a local tag"
git tag -d "$tag" >/dev/null
[ "$(upload check)" = "$tag" ] || fail "refused a clean pushed commit"
[ "$(git rev-parse 'refs/tags/private^{commit}')" = "$first" ] || fail "check pruned a local tag"
[ "$(git rev-parse refs/remotes/origin/pr/42)" = "$head" ] || fail "check pruned a review ref"
# Remove the branch only on the server. A stale origin/upload must not count.
git --git-dir="$work/origin.git" update-ref -d refs/heads/upload
if upload check 2>/dev/null; then fail "accepted a deleted origin branch"; fi
git push -q --no-follow-tags origin HEAD:refs/heads/upload
upload tag
upload tag
[ "$(git ls-remote --tags --refs origin | cut -f2)" = "refs/tags/$tag" ] || fail "unexpected tags on origin"
[ "$(git ls-remote origin "refs/tags/$tag^{}" | cut -f1)" = "$head" ] || fail "tagged the wrong commit"
