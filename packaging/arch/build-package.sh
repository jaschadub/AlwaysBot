#!/usr/bin/env bash
# Builds the Arch Linux package (alwaysbot-<version>-1-x86_64.pkg.tar.zst)
# from this checkout's committed files, with the PKGBUILD in this folder.
#
#   packaging/arch/build-package.sh [OUTPUT_FOLDER] [MAKEPKG_OPTIONS...]
#
# The version comes from Cargo.toml, so the PKGBUILD needs no edit for a
# release. The source tarball is made with `git archive` from HEAD under
# the name GitHub gives a tag's tarball, so the PKGBUILD reads the same in
# both cases. Uncommitted changes are not in the package.
#
# makepkg refuses to run as root. Run as root (as in CI's Arch container),
# the script builds as a "builder" user it creates. The build dependencies
# must be installed already, or pass --syncdeps when running as a user who
# may use sudo.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
out="${1:-${root}/target/arch}"
[ $# -gt 0 ] && shift
mkdir -p "$out"
out="$(cd "$out" && pwd)"

version="$(sed -n 's/^version = "\(.*\)"/\1/p' "${root}/Cargo.toml" | head -n1)"
[ -n "$version" ] || { echo "No version found in Cargo.toml" >&2; exit 1; }
# pacman versions cannot hold a hyphen; 0.4.0beta.3 sorts before 0.4.0.
pkgver="${version//-/}"

work="$(mktemp -d "${TMPDIR:-/tmp}/alwaysbot-arch.XXXXXX")"
trap 'rm -rf "$work"' EXIT

sed -e "s/^_version=.*/_version=${version}/" \
    -e "s/^pkgver=.*/pkgver=${pkgver}/" \
    "${root}/packaging/arch/PKGBUILD" > "${work}/PKGBUILD"
# safe.directory: in a container the checkout may belong to another user.
git -c safe.directory="$root" -C "$root" archive --format=tar.gz \
    --prefix="AlwaysBot-${version}/" -o "${work}/alwaysbot-${version}.tar.gz" HEAD
# The tarball has no .git, so tell the build which commit it is, for
# `alwaysbot --version`.
ALWAYSBOT_COMMIT="$(git -c safe.directory="$root" -C "$root" rev-parse HEAD)"
export ALWAYSBOT_COMMIT

mkdir "${work}/out"
if [ "$(id -u)" = 0 ]; then
    id builder >/dev/null 2>&1 || useradd --create-home builder
    chown -R builder "$work"
    runuser -u builder -- env -C "$work" PKGDEST="${work}/out" makepkg --noconfirm "$@"
else
    (cd "$work" && PKGDEST="${work}/out" makepkg --noconfirm "$@")
fi

cp "${work}"/out/*.pkg.tar.zst "$out/"
ls -l "$out"
