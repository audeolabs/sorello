#!/bin/sh
# What an upload to App Store Connect was built from (../ARCHITECTURE.md, section 13, "Versions"). The app in the
# .ipa names its commit in SorelloSourceCommit, which the App Store build writes.
#
#   upload-provenance.sh check <ipa>
#       Fails unless that commit is clean, is on GitHub, and no other commit already has the upload's tag.
#       Prints the tag, ios-v<version>-<build>.
#   upload-provenance.sh tag <ipa>
#       Tags that commit and pushes the tag. Run once Apple has taken the upload.
#
# Run from inside the repository, with origin pointing at GitHub.
set -eu

fail() {
    echo "upload-provenance: $*" >&2
    exit 1
}

[ $# -eq 2 ] || fail "usage: upload-provenance.sh check|tag <ipa>"
command=$1
ipa=$2
case "$command" in check|tag) ;; *) fail "usage: upload-provenance.sh check|tag <ipa>" ;; esac

work=$(mktemp -d "${TMPDIR:-/tmp}/sorello-provenance.XXXXXX")
trap 'rm -rf "$work"' EXIT
unzip -p "$ipa" Payload/Sorello.app/Info.plist > "$work/Info.plist" 2> /dev/null ||
    fail "$ipa holds no Payload/Sorello.app/Info.plist"
value() {
    plutil -extract "$1" raw -o - "$work/Info.plist" 2> /dev/null || true
}
commit=$(value SorelloSourceCommit)
version=$(value CFBundleShortVersionString)
build=$(value CFBundleVersion)
[ -n "$version" ] && [ -n "$build" ] || fail "the app in $ipa has no version or no build number"
tag="ios-v$version-$build"

case "$commit" in
    "") fail "the app in $ipa does not say which commit it was built from. Build it again with CHANNEL=appstore." ;;
    *-dirty) fail "the app in $ipa was built from ${commit%-dirty} with changes that were not committed. Commit them, then build again." ;;
esac
printf '%s\n' "$commit" | grep -Eqx '[0-9a-f]{40}' || fail "the app in $ipa names \"$commit\", which is not a commit"
git cat-file -e "$commit^{commit}" 2> /dev/null || fail "$commit, which the app in $ipa names, is not in this repository"

# The tag already on GitHub, if any: none, this commit's (an upload being tagged again), or another's.
remote_tag() {
    git ls-remote --tags origin "refs/tags/$tag^{}" "refs/tags/$tag" | awk '
        $2 ~ /\^\{\}$/ { peeled = $1 } $2 !~ /\^\{\}$/ { direct = $1 }
        END { print (peeled != "" ? peeled : direct) }'
}

case "$command" in
check)
    git fetch --quiet origin || fail "could not read GitHub, to see whether $commit is there"
    [ -n "$(git branch --remotes --contains "$commit")" ] ||
        fail "$commit is not on GitHub. Push it, then upload: the tag must name a commit others can read."
    on=$(remote_tag) || fail "could not read GitHub's tags"
    [ -z "$on" ] || [ "$on" = "$commit" ] || fail "$tag already names $on, not $commit. Raise the build number."
    echo "$tag"
    ;;
tag)
    if mine=$(git rev-parse --quiet --verify "refs/tags/$tag^{commit}"); then
        [ "$mine" = "$commit" ] || fail "a local tag $tag already names $mine, not $commit"
    else
        git tag --annotate --message "Sorello for iPhone $version ($build), uploaded to App Store Connect" "$tag" "$commit"
    fi
    git push --quiet origin "refs/tags/$tag" ||
        fail "the upload went to Apple, but the tag was not pushed. Push it with: git push origin refs/tags/$tag"
    echo "Tagged $commit $tag"
    ;;
esac
