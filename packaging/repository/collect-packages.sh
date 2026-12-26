#!/usr/bin/env bash
# Collects the packages the package repositories offer, from this project's
# published GitHub releases:
#
#   packaging/repository/collect-packages.sh OUTPUT_FOLDER
#
# It fills OUTPUT_FOLDER/stable and OUTPUT_FOLDER/beta with one .deb, one
# .rpm and one Arch Linux package each:
#
#   beta    the newest release, pre-releases such as 0.5.0-beta.1 included;
#   stable  the newest release that is not a pre-release. Until the first
#           one is out, the same as beta.
#
# A release can lack a package (its Arch build may have failed, or its files
# may still be uploading). That format then stays on the newest release that
# has it. A package is only taken when the release's SHA256SUMS lists it with
# the right checksum and SHA256SUMS carries the signature of the release
# workflow for that very tag; a file that fails the check stops the script.
#
# Needs gh (signed in, or GH_TOKEN set), jq and cosign.
set -euo pipefail

repo="${REPOSITORY:-jaschadub/AlwaysBot}"
out="${1:?usage: collect-packages.sh OUTPUT_FOLDER}"
mkdir -p "$out/stable" "$out/beta"
out="$(cd "$out" && pwd)"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

gh api "repos/${repo}/releases?per_page=30" > "$work/releases.json"

# Every published version, newest first. "~" makes sort put a pre-release
# before its release, as dpkg and rpm do.
mapfile -t versions < <(
    jq -r '.[] | select(.draft | not) | .tag_name' "$work/releases.json" |
        { grep -E '^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$' || true; } |
        sed -e 's/^v//' -e 's/-/~/' | sort -rV | sed 's/~/-/'
)
[ "${#versions[@]}" -gt 0 ] || { echo "No published releases in ${repo}" >&2; exit 1; }

# asset VERSION NAME: prints the id of a release file, or nothing.
asset() {
    jq -r --arg tag "v$1" --arg name "$2" \
        '.[] | select(.tag_name == $tag and (.draft | not)) | .assets[]
         | select(.name == $name and .state == "uploaded") | .id' \
        "$work/releases.json" | head -n1
}

# download VERSION NAME: gets a release file into the work folder once.
download() {
    local file="$work/$1/$2" id
    [ -e "$file" ] && return 0
    id="$(asset "$1" "$2")"
    [ -n "$id" ] || { echo "Release v$1 has no $2" >&2; return 1; }
    mkdir -p "$work/$1"
    gh api -H 'Accept: application/octet-stream' \
        "repos/${repo}/releases/assets/${id}" > "$file.part"
    mv "$file.part" "$file"
}

# checksums VERSION: gets SHA256SUMS and checks who signed it.
checksums() {
    [ -e "$work/$1/verified" ] && return 0
    download "$1" SHA256SUMS
    download "$1" SHA256SUMS.sigstore.json
    cosign verify-blob "$work/$1/SHA256SUMS" \
        --bundle "$work/$1/SHA256SUMS.sigstore.json" \
        --certificate-identity "https://github.com/${repo}/.github/workflows/release.yml@refs/tags/v$1" \
        --certificate-oidc-issuer https://token.actions.githubusercontent.com
    touch "$work/$1/verified"
}

# The names the release workflow gives the files.
name_of() {
    case "$1" in
        deb) echo "AlwaysBot_$2_amd64.deb" ;;
        rpm) echo "AlwaysBot-$2-1.x86_64.rpm" ;;
        arch) echo "alwaysbot-${2//-/}-1-x86_64.pkg.tar.zst" ;;
    esac
}

# take SUITE FORMAT VERSION...: puts the package of the first version that
# has one into the suite.
take() {
    local suite="$1" format="$2" version name
    shift 2
    for version in "$@"; do
        name="$(name_of "$format" "$version")"
        if [ -z "$(asset "$version" "$name")" ] ||
            [ -z "$(asset "$version" SHA256SUMS.sigstore.json)" ]; then
            continue
        fi
        checksums "$version"
        download "$version" "$name"
        # Exactly this name must be listed, with this checksum.
        (cd "$work/$version" &&
            awk -v name="$name" '$2 == name' SHA256SUMS > "$name.sum" &&
            sha256sum --check --strict "$name.sum")
        cp "$work/$version/$name" "$out/$suite/"
        echo "$suite: $name"
        return 0
    done
    echo "::warning::No release has a $format package for the $suite packages."
}

final=()
for version in "${versions[@]}"; do
    [[ "$version" == *-* ]] || final+=("$version")
done
[ "${#final[@]}" -gt 0 ] || final=("${versions[@]}")

for format in deb rpm arch; do
    take beta "$format" "${versions[@]}"
    take stable "$format" "${final[@]}"
done
