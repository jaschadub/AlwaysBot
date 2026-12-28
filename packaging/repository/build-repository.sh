#!/usr/bin/env bash
# Makes signed package repositories for apt, dnf/zypper and pacman out of the
# packages collect-packages.sh gathered:
#
#   packaging/repository/build-repository.sh PACKAGES_FOLDER OUTPUT_FOLDER URL
#
# PACKAGES_FOLDER has the folders "stable" and "beta"; URL is the address
# OUTPUT_FOLDER will be served at. The result is plain files for any web
# server:
#
#   alwaysbot.asc                 the public key everything is signed with
#   apt/                          suites "stable" and "beta", one shared pool
#   apt/alwaysbot.sources         the entry for /etc/apt/sources.list.d
#   rpm/stable, rpm/beta          one repository each
#   rpm/alwaysbot.repo            the entry for /etc/yum.repos.d
#   arch/stable, arch/beta        one pacman repository each
#
# The signing key is the only secret key in the current GNUPGHOME, without a
# passphrase. Needs gpg, apt-ftparchive (apt-utils), createrepo_c, rpmsign
# (rpm) and repo-add (pacman-package-manager); all are in Ubuntu 24.04.
set -euo pipefail

packages="$(cd "${1:?packages folder}" && pwd)"
out="${2:?output folder}"
url="${3:?address}"
url="${url%/}"
rm -rf "$out"
mkdir -p "$out"
out="$(cd "$out" && pwd)"

mapfile -t keys < <(gpg --batch --list-secret-keys --with-colons |
    awk -F: '$1 == "sec" { primary = 1 } $1 == "fpr" && primary { print $10; primary = 0 }')
[ "${#keys[@]}" = 1 ] || { echo "Expected one signing key, found ${#keys[@]}" >&2; exit 1; }
key="${keys[0]}"
echo "Signing with ${key}"
gpg --batch --armor --export "$key" > "$out/alwaysbot.asc"

sign() { gpg --batch --yes --local-user "$key" --digest-algo SHA512 "$@"; }

# --- apt ---------------------------------------------------------------------

mkdir -p "$out/apt/pool"
for suite in stable beta; do
    binary="dists/$suite/main/binary-amd64"
    mkdir -p "$out/apt/$binary"
    # The same package can be in both suites; it is stored once.
    cp "$packages/$suite"/*.deb "$out/apt/pool/"
    list="$(mktemp -d)"
    mkdir "$list/pool"
    cp "$packages/$suite"/*.deb "$list/pool/"
    (cd "$list" && apt-ftparchive packages pool) > "$out/apt/$binary/Packages"
    rm -rf "$list"
    grep -q '^Package: ' "$out/apt/$binary/Packages"
    gzip -9nk "$out/apt/$binary/Packages"
    # Lists by checksum, so apt never mixes an old index with a new one.
    mkdir -p "$out/apt/$binary/by-hash/SHA256"
    for index in Packages Packages.gz; do
        sum="$(sha256sum "$out/apt/$binary/$index" | cut -d' ' -f1)"
        cp "$out/apt/$binary/$index" "$out/apt/$binary/by-hash/SHA256/$sum"
    done
    release="$(mktemp)"
    apt-ftparchive \
        -o APT::FTPArchive::Release::Origin=AlwaysBot \
        -o APT::FTPArchive::Release::Label=AlwaysBot \
        -o APT::FTPArchive::Release::Suite="$suite" \
        -o APT::FTPArchive::Release::Codename="$suite" \
        -o APT::FTPArchive::Release::Architectures=amd64 \
        -o APT::FTPArchive::Release::Components=main \
        -o APT::FTPArchive::Release::Acquire-By-Hash=yes \
        -o APT::FTPArchive::MD5=false -o APT::FTPArchive::SHA1=false \
        -o APT::FTPArchive::SHA512=false \
        release "$out/apt/dists/$suite" > "$release"
    mv "$release" "$out/apt/dists/$suite/Release"
    chmod 644 "$out/apt/dists/$suite/Release"
    sign --clearsign --output "$out/apt/dists/$suite/InRelease" "$out/apt/dists/$suite/Release"
    sign --armor --detach-sign --output "$out/apt/dists/$suite/Release.gpg" "$out/apt/dists/$suite/Release"
done
cat > "$out/apt/alwaysbot.sources" <<END
# AlwaysBot packages. Change "stable" to "beta" to get betas too.
Types: deb
URIs: $url/apt
Suites: stable
Components: main
Architectures: amd64
Signed-By: /etc/apt/keyrings/alwaysbot.asc
END

# --- dnf and zypper ----------------------------------------------------------

for suite in stable beta; do
    mkdir -p "$out/rpm/$suite"
    cp "$packages/$suite"/*.rpm "$out/rpm/$suite/"
    # A signature inside each package as well, since rpm wants one. It makes
    # this copy differ from the release's file, which cosign signed.
    rpmsign --define "_gpg_name $key" --define '_gpg_digest_algo sha512' \
        --addsign "$out/rpm/$suite"/*.rpm > /dev/null
    createrepo_c --quiet --checksum sha256 "$out/rpm/$suite"
    sign --armor --detach-sign --output "$out/rpm/$suite/repodata/repomd.xml.asc" \
        "$out/rpm/$suite/repodata/repomd.xml"
done
cat > "$out/rpm/alwaysbot.repo" <<END
# AlwaysBot packages. Change "stable" to "beta" to get betas too.
[alwaysbot]
name=AlwaysBot
baseurl=$url/rpm/stable
enabled=1
autorefresh=1
gpgcheck=1
repo_gpgcheck=1
gpgkey=$url/alwaysbot.asc
END

# --- pacman ------------------------------------------------------------------

for suite in stable beta; do
    compgen -G "$packages/$suite/*.pkg.tar.zst" > /dev/null || continue
    mkdir -p "$out/arch/$suite"
    cp "$packages/$suite"/*.pkg.tar.zst "$out/arch/$suite/"
    for package in "$out/arch/$suite"/*.pkg.tar.zst; do
        sign --detach-sign --output "$package.sig" "$package"
    done
    (cd "$out/arch/$suite" &&
        repo-add --quiet --sign --key "$key" alwaysbot.db.tar.gz ./*.pkg.tar.zst)
    # repo-add makes links; a web page host needs real files.
    for name in db files; do
        for suffix in '' .sig; do
            rm -f "$out/arch/$suite/alwaysbot.$name$suffix"
            mv "$out/arch/$suite/alwaysbot.$name.tar.gz$suffix" "$out/arch/$suite/alwaysbot.$name$suffix"
        done
    done
done

(cd "$out" && find . -type f | sort)
