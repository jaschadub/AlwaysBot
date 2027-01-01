#!/usr/bin/env bash
#
#              ▄███▄     ▄███▄
#              █████     █████
#              ▀███▀     ▀███▀
#
#                   ╰───╯
#
#   AlwaysBot installer
#   https://alwaysbot.org  ·  https://github.com/jaschadub/AlwaysBot
#   Apache License 2.0
#
# (The face above is the one `alwaysbot face` draws in your terminal.)
#
# WHAT THIS SCRIPT DOES
#
#   1. Works out your system: Linux on 64-bit x86, or a Mac
#      with Apple silicon. Windows has an installer of its own, on the
#      releases page.
#   2. Asks GitHub which release is the newest, betas included, and picks
#      the right file from it: the .deb on Debian/Ubuntu, the .rpm on
#      Fedora/openSUSE, the Arch Linux package on Arch and its relatives,
#      the AppImage anywhere else (also where the system itself is
#      read-only, such as Fedora Silverblue, Bazzite and SteamOS), the
#      .dmg on a Mac.
#   3. Downloads that file and the release's SHA256SUMS into a temporary
#      folder, and checks it:
#        - the file's SHA-256 must match the line in SHA256SUMS, always;
#        - when `cosign` is installed, SHA256SUMS itself must carry a valid
#          Sigstore signature made by AlwaysBot's release workflow for that
#          exact tag. Then the checksum proves the file came from there too.
#      Any mismatch stops the script, and nothing is installed.
#   4. Installs the file. This is the one step that needs administrator
#      rights (sudo) for a package; the script says so before it asks.
#      AlwaysBot then has its icon where you start programs: the app menu
#      on Linux, Applications on a Mac. The packages bring that entry
#      themselves; for the AppImage and the tarball the script adds one
#      for your user, under ~/.local/share.
#      Then, for a package, it asks whether new versions should come with
#      your system's updates. A yes adds AlwaysBot's package source and the
#      key its packages are signed with; the default is no.
#   5. Looks at the optional parts and lists what is found and missing:
#        - gtk-layer-shell, which lets pet mode walk on Wayland desktops;
#        - a speech recognition model, so the bot can hear you;
#        - Piper and its voice, so the bot can speak its replies;
#        - Ollama and a model, so the bot can think on this computer
#          without sending anything to the cloud.
#      It installs none of them unless you say so: one question, "Set up
#      the optional parts now?", defaults to no, and a yes walks through
#      the missing ones, asking before each. AlwaysBot's welcome window
#      and Settings can set them all up later instead.
#   6. Runs `alwaysbot doctor`, which says what is in place and what is
#      still missing.
#
# WHAT IT DOES NOT DO
#
#   - It sends nothing about you anywhere. It talks to api.github.com and
#     github.com for the release, your system's package manager for the
#     package and its libraries, and only if you say yes to them, to
#     ollama.com (Ollama), huggingface.co (the voice models) and Python's
#     package index (Piper).
#   - It never runs sudo without first printing what for.
#   - It adds no package source unless you say yes to that question (or
#     pass --with-updates). The one other change outside AlwaysBot's own
#     files is `pipx ensurepath`, if you install Piper, which puts
#     ~/.local/bin on your PATH.
#
# HOW TO RUN IT
#
#   The careful way: download it, read it, then run it.
#
#       curl -fsSLO https://alwaysbot.org/install.sh
#       less install.sh
#       bash install.sh
#
#   The quick way, if you trust it already:
#
#       curl -fsSL https://alwaysbot.org/install.sh | bash
#
#   Options (with the quick way, pass them as `| bash -s -- --dry-run`):
#
#       --dry-run         Show every step and command, change nothing.
#       --yes             Do not ask about installing AlwaysBot itself.
#                         Installs no optional parts; add --with-... for
#                         those. For scripts and CI.
#       --with-updates    Add AlwaysBot's package source, unasked, so new
#                         versions come with your system's updates.
#       --no-updates      Do not ask about it.
#       --with-extras     Install every missing optional part, unasked.
#       --with-ollama     Install Ollama and a model, unasked.
#       --with-voice      Install the speech model and Piper, unasked.
#       --with-layer-shell  Install gtk-layer-shell, unasked.
#       --no-ollama, --no-voice, --no-layer-shell
#                         Leave that part out of the walk-through.
#       --release TAG     Install this release (for example v0.4.0-beta.3)
#                         instead of the newest one.
#       --format FORMAT   deb, rpm, arch, appimage or tarball (Linux only), to
#                         override the automatic pick.
#       --require-signature
#                         Stop when cosign is not installed, instead of
#                         going ahead on the checksum alone.
#       --help            Show this help.
#
# ENVIRONMENT
#
#   GITHUB_TOKEN or GH_TOKEN, if set, is sent to api.github.com only, to
#   avoid its hourly limit for anonymous requests (useful in CI).
#
# REQUIREMENTS
#
#   bash (3.2 or newer, so the Mac's own bash works), curl, and sha256sum
#   or shasum. The script is checked with shellcheck.
#
# ---------------------------------------------------------------------------

# Stop on the first failed command (-e), on unset variables (-u), and when
# any part of a pipeline fails (pipefail). Errors never pass silently.
set -euo pipefail

# Where the releases live. The certificate identity below is what the
# release workflow's Sigstore signature must name; anything else is
# rejected. The repository name is CamelCase on GitHub, and the identity
# must match it exactly.
REPO="jaschadub/AlwaysBot"
API="https://api.github.com/repos/${REPO}"
DOWNLOAD="https://github.com/${REPO}/releases/download"
PACKAGES="https://docs.alwaysbot.org/packages"   # the package repositories
OIDC_ISSUER="https://token.actions.githubusercontent.com"

# The Piper voice the app itself downloads (Amy, US English), with the
# same SHA-256 sums it checks (crates/alwaysbot-audio/src/fetch.rs).
PIPER_VOICE_URL="https://huggingface.co/rhasspy/piper-voices/resolve/main/en/en_US/amy/medium/en_US-amy-medium.onnx"
PIPER_VOICE_SHA="cf9ccdec59f05adee47173f6fb4d89e8b0c5f30c178748d2572fe4efd1d2724c"
PIPER_SETTINGS_SHA="27490c2197e3e7b566b051fc0b1dae21200e72b44c209731419effdbbe0789e5"

# The speech recognition model the app downloads (Whisper base, English),
# also from fetch.rs.
WHISPER_URL="https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin"
WHISPER_SHA="a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002"

# ---------------------------------------------------------------------------
# Options
# ---------------------------------------------------------------------------

DRY_RUN=0
ASSUME_YES=0
WANT_OLLAMA=1
WANT_VOICE=1
WANT_LAYER_SHELL=1
WITH_OLLAMA=0
WITH_VOICE=0
WITH_LAYER_SHELL=0
WITH_UPDATES=0
WANT_UPDATES=1
REQUIRE_SIGNATURE=0
RELEASE=""
FORMAT=""

usage() {
    # Print the "Options" part of the header comment, so the help text and
    # the documentation in this file can never disagree.
    sed -n '/^#   Options/,/^#       --help/p' "$0" 2>/dev/null | sed 's/^#//' ||
        echo "See the comments at the top of install.sh for the options."
}

while [ $# -gt 0 ]; do
    case "$1" in
        --dry-run) DRY_RUN=1 ;;
        --yes | -y) ASSUME_YES=1 ;;
        --no-ollama) WANT_OLLAMA=0 ;;
        --no-voice | --no-piper) WANT_VOICE=0 ;;
        --no-layer-shell) WANT_LAYER_SHELL=0 ;;
        --with-updates) WITH_UPDATES=1 ;;
        --no-updates) WANT_UPDATES=0 ;;
        --with-extras) WITH_OLLAMA=1 WITH_VOICE=1 WITH_LAYER_SHELL=1 ;;
        --with-ollama) WITH_OLLAMA=1 ;;
        --with-voice) WITH_VOICE=1 ;;
        --with-layer-shell) WITH_LAYER_SHELL=1 ;;
        --require-signature) REQUIRE_SIGNATURE=1 ;;
        --release)
            [ $# -ge 2 ] || { echo "--release needs a tag, such as v0.4.0-beta.3" >&2; exit 2; }
            RELEASE="$2"
            shift
            ;;
        --format)
            [ $# -ge 2 ] || { echo "--format needs deb, rpm, arch, appimage or tarball" >&2; exit 2; }
            FORMAT="$2"
            shift
            ;;
        --help | -h) usage; exit 0 ;;
        *) echo "Unknown option: $1 (try --help)" >&2; exit 2 ;;
    esac
    shift
done

# ---------------------------------------------------------------------------
# Small helpers
# ---------------------------------------------------------------------------

# Colors only when writing to a terminal, so logs stay clean.
if [ -t 1 ]; then
    BOLD=$'\033[1m' DIM=$'\033[2m' RED=$'\033[31m' GREEN=$'\033[32m' YELLOW=$'\033[33m' RESET=$'\033[0m'
else
    BOLD="" DIM="" RED="" GREEN="" YELLOW="" RESET=""
fi

step() { printf '\n%s==> %s%s\n' "$BOLD" "$*" "$RESET"; }
info() { printf '    %s\n' "$*"; }
ok() { printf '    %s✓ %s%s\n' "$GREEN" "$*" "$RESET"; }
warn() { printf '    %s! %s%s\n' "$YELLOW" "$*" "$RESET" >&2; }
die() { printf '\n%sStopped: %s%s\n' "$RED" "$*" "$RESET" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

# Run a command that changes something, or only show it in a dry run.
# Every change this script makes goes through here (or through as_root
# below), so --dry-run really does change nothing.
run() {
    if [ "$DRY_RUN" = 1 ]; then
        printf '    %s[dry run] %s%s\n' "$DIM" "$*" "$RESET"
    else
        printf '    %s$ %s%s\n' "$DIM" "$*" "$RESET"
        "$@"
    fi
}

# Run a command as root. The first argument says why, and it is printed
# before sudo asks for your password, so you always know what the password
# is for. Already root (in a container, say): no sudo needed.
as_root() {
    local why="$1"
    shift
    info "Needs administrator rights to ${why}."
    if [ "$(id -u)" = 0 ]; then
        run "$@"
    elif have sudo; then
        run sudo "$@"
    else
        die "this step needs root and sudo is not installed. Run as root, or install sudo."
    fi
}

# Ask a yes/no question. With --yes, the answer is yes. When the script
# comes through a pipe (curl ... | bash), its standard input is the script
# itself, so the answer is read from the terminal (/dev/tty) instead. With
# no terminal at all, the answer is no: nothing optional happens unasked.
ask() {
    local question="$1" answer=""
    if [ "$ASSUME_YES" = 1 ]; then
        info "${question} yes (--yes)"
        return 0
    fi
    if ! { : </dev/tty; } 2>/dev/null; then
        info "${question} no (no terminal to ask on)"
        return 1
    fi
    printf '    %s%s [y/N] %s' "$BOLD" "$question" "$RESET"
    read -r answer </dev/tty || answer=""
    case "$answer" in
        [yY] | [yY][eE][sS]) return 0 ;;
        *) return 1 ;;
    esac
}

# Fetch a URL to a file. -f fails on HTTP errors instead of saving an error
# page, -L follows GitHub's redirects to its file storage, and --proto
# keeps every hop on HTTPS.
fetch() {
    curl -fL --proto '=https' --tlsv1.2 --retry 3 -sS -o "$2" "$1"
}

# Print a file's SHA-256 with whichever tool this system has.
sha256_of() {
    if have sha256sum; then
        sha256sum "$1" | cut -d' ' -f1
    else
        shasum -a 256 "$1" | cut -d' ' -f1
    fi
}

# Download a model file and keep it only if its SHA-256 is the expected
# one. It lands in the temporary folder first and is moved into place
# after the check, so a broken or altered download never ends up where the
# bot looks for it.
fetch_checked() {
    local url="$1" sha="$2" dest="$3" tmp
    tmp="${WORK}/$(basename "$dest")"
    if [ "$DRY_RUN" = 1 ]; then
        info "[dry run] would download ${url}"
        info "[dry run] and keep it as ${dest} if its SHA-256 matches"
        return 0
    fi
    fetch "$url" "$tmp" || die "could not download ${url}."
    [ "$(sha256_of "$tmp")" = "$sha" ] ||
        die "$(basename "$dest") does not match its checksum; it was not kept."
    run mv "$tmp" "$dest"
}

# ---------------------------------------------------------------------------
# 1. Which system is this?
# ---------------------------------------------------------------------------

[ "$DRY_RUN" = 1 ] && printf '%sDry run: nothing will be downloaded, installed or changed.%s\n' "$YELLOW" "$RESET"

step "Checking this system"

have curl || die "curl is needed to download AlwaysBot. Install it with your package manager first."
have sha256sum || have shasum || die "sha256sum or shasum is needed to check the download."

OS="$(uname -s)"
ARCH="$(uname -m)"
PKG=""   # the package manager we install with: apt, dnf, zypper, pacman or none
FORMAT_PICKED=0   # 1 when the format was picked here rather than with --format

case "$OS" in
    Linux)
        [ "$ARCH" = x86_64 ] ||
            die "ready-built packages are for 64-bit x86 Linux only, and this is ${ARCH}. See https://docs.alwaysbot.org/install/#from-source to build it."
        # Pick the package format from the package manager this system
        # uses. apt means a .deb; dnf or zypper mean an .rpm; pacman means
        # the Arch Linux package. Anything else gets the AppImage, which
        # runs without installing.
        # Some systems are read-only and take no packages this way: Fedora
        # Silverblue, Kinoite and Bazzite (ostree), and SteamOS.
        if [ -e /run/ostree-booted ] || grep -qs '^ID=steamos' /etc/os-release; then
            PKG=none
        elif have apt-get && have dpkg; then
            PKG=apt
        elif have dnf; then
            PKG=dnf
        elif have zypper; then
            PKG=zypper
        elif have pacman; then
            PKG=pacman
        else
            PKG=none
        fi
        if [ -z "$FORMAT" ]; then
            FORMAT_PICKED=1
            case "$PKG" in
                apt) FORMAT=deb ;;
                dnf | zypper) FORMAT=rpm ;;
                pacman) FORMAT=arch ;;
                *) FORMAT=appimage ;;
            esac
        fi
        case "$FORMAT" in
            deb) [ "$PKG" = apt ] || die "--format deb needs apt (Debian, Ubuntu)." ;;
            rpm) [ "$PKG" = dnf ] || [ "$PKG" = zypper ] || die "--format rpm needs dnf or zypper." ;;
            arch) [ "$PKG" = pacman ] || die "--format arch needs pacman (Arch Linux)." ;;
            appimage | tarball) ;;
            *) die "unknown --format ${FORMAT}: use deb, rpm, arch, appimage or tarball." ;;
        esac
        if [ "$FORMAT" = arch ]; then
            ok "Linux ${ARCH}, installing the Arch Linux package"
        else
            ok "Linux ${ARCH}, installing the ${FORMAT}"
        fi
        # The packages' speech recognition is built for AVX2.
        if [ -r /proc/cpuinfo ] && ! grep -qw avx2 /proc/cpuinfo; then
            warn "This processor has no AVX2, which the packages' speech recognition needs."
            warn "Text chat works; for voice, build from source: https://docs.alwaysbot.org/install/#from-source"
        fi
        ;;
    Darwin)
        [ "$ARCH" = arm64 ] ||
            die "the Mac build is for Apple silicon (M1 and later) only, and this Mac is ${ARCH}."
        [ -z "$FORMAT" ] || [ "$FORMAT" = dmg ] || die "--format is for Linux; a Mac always gets the .dmg."
        FORMAT=dmg
        PKG=brew   # used only for the optional parts, and only if present
        ok "macOS on Apple silicon"
        warn "The Mac app is not signed by Apple yet, and some parts are not on the Mac."
        warn "See https://docs.alwaysbot.org/macos/ for what works so far."
        ;;
    MINGW* | MSYS* | CYGWIN*)
        die "this script is for Linux and Macs. On Windows, download the installer (the file ending in _x64-setup.exe) from https://github.com/${REPO}/releases/latest"
        ;;
    *)
        die "AlwaysBot has packages for Linux, Windows 11 and macOS, and this is ${OS}."
        ;;
esac

# ---------------------------------------------------------------------------
# 2. Which release?
# ---------------------------------------------------------------------------
#
# GitHub's "latest release" link skips releases marked as pre-releases, and
# AlwaysBot is in beta, so the script asks for the list of releases instead
# and takes the newest one. The JSON is read with grep and sed rather than
# jq, so nothing extra has to be installed; only two fields are needed.

step "Finding the release"

# Ask GitHub's API for the list of releases. Without a token GitHub allows
# 60 such requests an hour per network address, which shared networks and
# CI runners can use up; when GITHUB_TOKEN or GH_TOKEN is set in your
# environment, it is sent to api.github.com (and nowhere else) to lift
# that limit. No token is needed for normal use.
list_releases() {
    local token="${GITHUB_TOKEN:-${GH_TOKEN:-}}"
    if [ -n "$token" ]; then
        curl -fsSL --proto '=https' -H "Authorization: Bearer ${token}" "${API}/releases?per_page=5"
    else
        curl -fsSL --proto '=https' "${API}/releases?per_page=5"
    fi
}

if [ -z "$RELEASE" ]; then
    # Fetch first, then read: piping curl straight into grep would cut the
    # download short as soon as grep has its line.
    if releases="$(list_releases 2>/dev/null)"; then
        RELEASE="$(printf '%s\n' "$releases" | grep '"tag_name"' | head -n1 |
            sed 's/.*"tag_name": *"\([^"]*\)".*/\1/')"
    else
        # The API refused (most often its hourly limit) or could not be
        # reached. github.com's "latest release" link still answers: it
        # redirects to the newest release's page, whose address ends in the
        # tag. It skips releases marked as pre-releases, so say so.
        warn "api.github.com did not answer (perhaps its hourly limit); using github.com's latest-release link instead."
        warn "That link skips pre-releases; --release TAG picks one by name."
        RELEASE="$(curl -fsSI --proto '=https' "https://github.com/${REPO}/releases/latest" 2>/dev/null |
            tr -d '\r' | sed -n 's#^[Ll]ocation: .*/releases/tag/##p' | head -n1)" ||
            die "could not reach GitHub to find the newest release."
    fi
    [ -n "$RELEASE" ] || die "could not find the newest release on GitHub; try --release TAG."
fi
VERSION="${RELEASE#v}"

# The file names follow the release workflow's naming
# (.github/workflows/release.yml).
case "$FORMAT" in
    deb) FILE="AlwaysBot_${VERSION}_amd64.deb" ;;
    rpm) FILE="AlwaysBot-${VERSION}-1.x86_64.rpm" ;;
    # pacman versions have no hyphen: 0.4.0-beta.3 becomes 0.4.0beta.3.
    arch) FILE="alwaysbot-${VERSION//-/}-1-x86_64.pkg.tar.zst" ;;
    appimage) FILE="AlwaysBot_${VERSION}_amd64.AppImage" ;;
    tarball) FILE="alwaysbot-${VERSION}-linux-x86_64.tar.gz" ;;
    dmg) FILE="AlwaysBot_${VERSION}_aarch64_unsigned.dmg" ;;
esac

# Older releases have no Arch Linux package. When the script
# picked it (no --format), take the AppImage from such a release instead.
# This only asks whether the file is there, so a dry run does it too.
if [ "$FORMAT" = arch ] && [ "$FORMAT_PICKED" = 1 ] &&
    ! curl -fsSIL --proto '=https' -o /dev/null "${DOWNLOAD}/${RELEASE}/${FILE}" 2>/dev/null; then
    warn "${RELEASE} has no Arch Linux package; installing the AppImage instead."
    FORMAT=appimage
    FILE="AlwaysBot_${VERSION}_amd64.AppImage"
fi
# Older releases have the Mac app under a longer name. As above,
# a dry run asks too.
if [ "$FORMAT" = dmg ]; then
    older="AlwaysBot_${VERSION}_aarch64_EXPERIMENTAL-unsigned.dmg"
    if ! curl -fsSIL --proto '=https' -o /dev/null "${DOWNLOAD}/${RELEASE}/${FILE}" 2>/dev/null &&
        curl -fsSIL --proto '=https' -o /dev/null "${DOWNLOAD}/${RELEASE}/${older}" 2>/dev/null; then
        FILE="$older"
    fi
fi
ok "${RELEASE}: ${FILE}"

# ---------------------------------------------------------------------------
# 3. Download and check
# ---------------------------------------------------------------------------

step "Downloading and checking ${FILE}"

# A private temporary folder, removed again however the script ends.
WORK="$(mktemp -d "${TMPDIR:-/tmp}/alwaysbot-install.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
# Readable (not writable) by others, so apt's unprivileged download user
# can read the .deb; otherwise apt prints a permission notice. The files
# are public release files, and only you can change them.
chmod 755 "$WORK"

IDENTITY="https://github.com/${REPO}/.github/workflows/release.yml@refs/tags/${RELEASE}"

if [ "$DRY_RUN" = 1 ]; then
    info "[dry run] would download ${DOWNLOAD}/${RELEASE}/${FILE}"
    info "[dry run] would check it against SHA256SUMS (signed: ${IDENTITY})"
else
    for name in "$FILE" SHA256SUMS SHA256SUMS.sigstore.json; do
        fetch "${DOWNLOAD}/${RELEASE}/${name}" "${WORK}/${name}" ||
            die "could not download ${name} from release ${RELEASE}."
    done

    # The signature first: if cosign is here, SHA256SUMS must have been
    # signed by the release workflow for this tag, and logged in the public
    # Sigstore transparency log. A forged or edited SHA256SUMS fails here.
    if have cosign; then
        # cosign needs to reach Sigstore (tuf-repo-cdn.sigstore.dev) for
        # its trusted keys; its own message is shown if that fails.
        if ! cosign_out="$(cosign verify-blob "${WORK}/SHA256SUMS" \
            --bundle "${WORK}/SHA256SUMS.sigstore.json" \
            --certificate-identity "$IDENTITY" \
            --certificate-oidc-issuer "$OIDC_ISSUER" 2>&1)"; then
            printf '%s\n' "$cosign_out" | sed 's/^/    cosign: /' >&2
            die "the Sigstore signature on SHA256SUMS did not verify (see cosign's message above). Nothing was installed."
        fi
        ok "SHA256SUMS is signed by AlwaysBot's release workflow for ${RELEASE}"
    elif [ "$REQUIRE_SIGNATURE" = 1 ]; then
        die "cosign is not installed and --require-signature was given. Install cosign: https://docs.sigstore.dev/cosign/system_config/installation/"
    else
        warn "cosign is not installed, so the signature cannot be checked; going on the checksum alone."
        warn "Install cosign and run again (or add --require-signature) for the full check."
    fi

    # Then the checksum: the file must match its line in SHA256SUMS
    # exactly. A file with no line counts as a mismatch.
    expected="$(awk -v f="$FILE" '$2 == f || $2 == "*"f { print $1 }' "${WORK}/SHA256SUMS")"
    [ -n "$expected" ] || die "${FILE} is not listed in SHA256SUMS; nothing was installed."
    actual="$(sha256_of "${WORK}/${FILE}")"
    [ "$expected" = "$actual" ] ||
        die "${FILE} does not match its checksum (expected ${expected}, got ${actual}); nothing was installed."
    ok "SHA-256 matches"
fi

# ---------------------------------------------------------------------------
# 4. Install
# ---------------------------------------------------------------------------

step "Installing AlwaysBot ${VERSION}"

BIN_DIR="${HOME}/.local/bin"   # where user-only installs go (AppImage, tarball)
ALWAYSBOT="alwaysbot"           # how to call the command line program afterwards
IN_MENU=1                       # 0 when the app menu entry could not be added

# Put the AppImage in the app menu, with its icon. The packages bring an
# entry of their own, and `alwaysbot launcher on` writes one for the tarball,
# but the AppImage has no command line program, so it is done here. The file
# is the one `alwaysbot launcher` writes, with the same mark (the last line),
# so a later `alwaysbot launcher on` or `off` takes it for its own. An entry
# without that mark was made by hand and is left alone.
add_appimage_to_menu() {
    local program="$1" data="${XDG_DATA_HOME:-}" entry icon picture fresh
    case "$data" in
        /*) ;;
        *) data="${HOME}/.local/share" ;;
    esac
    entry="${data}/applications/alwaysbot.desktop"
    icon="${data}/icons/hicolor/128x128/apps/alwaysbot.png"
    if [ "$DRY_RUN" = 1 ]; then
        info "[dry run] would add AlwaysBot to the app menu: ${entry}"
        info "[dry run] with its icon: ${icon}"
        return 0
    fi
    if [ -e "$entry" ] && ! grep -qx 'X-AlwaysBot-Launcher=true' "$entry"; then
        info "${entry} was made by hand, so it is left as it is."
        return 0
    fi
    # These would need escaping in the entry; a home folder with one of them
    # is rare enough to leave to its owner.
    case "$program" in
        *[\"\`\$\\%]* | *[[:cntrl:]]*)
            warn "${program} has characters an app menu entry cannot hold; no entry was added."
            return 1
            ;;
    esac
    # The icon is inside the AppImage, which unpacks without FUSE.
    picture="squashfs-root/usr/share/icons/hicolor/128x128/apps/alwaysbot-desktop.png"
    (cd "$WORK" && "$program" --appimage-extract "${picture#squashfs-root/}") >/dev/null 2>&1 || true
    fresh="${WORK}/alwaysbot.desktop"
    printf '%s\n' \
        '[Desktop Entry]' \
        'Type=Application' \
        'Name=AlwaysBot' \
        'Comment=A local, always-on desktop AI buddy' \
        "Exec=\"${program}\"" \
        'Icon=alwaysbot' \
        'Terminal=false' \
        'Categories=Utility;' \
        'StartupWMClass=alwaysbot-desktop' \
        'X-AlwaysBot-Launcher=true' >"$fresh"
    if [ ! -f "${WORK}/${picture}" ] ||
        ! run mkdir -p "$(dirname "$icon")" "$(dirname "$entry")" ||
        ! run install -m 644 "${WORK}/${picture}" "$icon" ||
        ! run install -m 644 "$fresh" "$entry"; then
        warn "could not add AlwaysBot to the app menu."
        return 1
    fi
    ok "added AlwaysBot to the app menu"
}

case "$FORMAT" in
    deb)
        # Refresh apt's package lists first, so the libraries the package
        # depends on can be found. apt wants a path with a slash to treat
        # the argument as a file; it installs what the package depends on
        # and recommends along with it.
        as_root "refresh apt's package lists" apt-get update
        as_root "install the .deb package with apt" \
            apt-get install -y "${WORK}/${FILE}"
        ;;
    rpm)
        if [ "$PKG" = dnf ]; then
            as_root "install the .rpm package with dnf" dnf install -y "${WORK}/${FILE}"
        else
            # The package itself carries no rpm signature (its integrity
            # was checked above with SHA256SUMS and cosign instead), so
            # zypper has to be told to accept that.
            as_root "install the .rpm package with zypper" \
                zypper --non-interactive install --allow-unsigned-rpm "${WORK}/${FILE}"
        fi
        ;;
    arch)
        # pacman installs the libraries the package depends on from your
        # configured repositories. The package carries no pacman signature
        # (it was checked above with SHA256SUMS and cosign instead), and
        # pacman's default setting accepts that for a local file. If a
        # library cannot be found, update the system first
        # (sudo pacman -Syu) and run the script again.
        as_root "install the Arch Linux package with pacman" \
            pacman -U --noconfirm "${WORK}/${FILE}"
        ;;
    appimage)
        # No root needed: the AppImage is one file in your own bin folder.
        # It holds the desktop face only; the `alwaysbot` command line
        # program comes with the .deb, .rpm, Arch package or tarball.
        run mkdir -p "$BIN_DIR"
        run install -m 755 "${WORK}/${FILE}" "${BIN_DIR}/AlwaysBot.AppImage"
        ALWAYSBOT=""
        add_appimage_to_menu "${BIN_DIR}/AlwaysBot.AppImage" || IN_MENU=0
        info "If it does not start, it needs FUSE 2 (on Ubuntu: sudo apt install libfuse2t64)."
        ;;
    tarball)
        # Both programs as plain files in your own bin folder, no root.
        # They need the system libraries listed in the install guide.
        run mkdir -p "$BIN_DIR"
        run tar -xzf "${WORK}/${FILE}" -C "$WORK"
        if [ "$DRY_RUN" = 0 ]; then
            for prog in alwaysbot alwaysbot-desktop; do
                found="$(find "$WORK" -type f -name "$prog" | head -n1)"
                [ -n "$found" ] && run install -m 755 "$found" "${BIN_DIR}/${prog}"
            done
        fi
        ALWAYSBOT="${BIN_DIR}/alwaysbot"
        # Only the packages bring an app menu entry; versions that know
        # `alwaysbot launcher` add one for the tarball too.
        if [ "$DRY_RUN" = 1 ]; then
            info "[dry run] would add AlwaysBot to the app menu (alwaysbot launcher on)"
        elif "$ALWAYSBOT" launcher on >/dev/null 2>&1; then
            ok "added AlwaysBot to the app menu"
        else
            IN_MENU=0
            warn "could not add AlwaysBot to the app menu; \`alwaysbot launcher on\` says why."
        fi
        case ":${PATH}:" in
            *":${BIN_DIR}:"*) ;;
            *) warn "${BIN_DIR} is not on your PATH; add it to run alwaysbot by name." ;;
        esac
        ;;
    dmg)
        # Mount the disk image, copy the app to /Applications, unmount.
        if [ "$DRY_RUN" = 1 ]; then
            info "[dry run] would copy AlwaysBot.app from the .dmg to /Applications"
        else
            mnt="${WORK}/mnt"
            mkdir -p "$mnt"
            run hdiutil attach -nobrowse -readonly -mountpoint "$mnt" "${WORK}/${FILE}" >/dev/null
            run rm -rf /Applications/AlwaysBot.app
            run cp -R "${mnt}/AlwaysBot.app" /Applications/
            run hdiutil detach "$mnt" >/dev/null
        fi
        # macOS refuses apps that Apple has not signed. The file was just
        # checked with SHA256SUMS (and cosign, when present), so the
        # quarantine mark can be lifted safely; without this, macOS says
        # the app "is damaged" and will not open it.
        if ask "Let macOS open the unsigned app (removes the download quarantine mark)?"; then
            run xattr -dr com.apple.quarantine /Applications/AlwaysBot.app
        else
            info "Then open it once from Applications and allow it under System Settings > Privacy & Security."
        fi
        # The command line program lives inside the app bundle.
        ALWAYSBOT="/Applications/AlwaysBot.app/Contents/MacOS/alwaysbot"
        if ask "Make the alwaysbot command available in your terminal (a link in /usr/local/bin)?"; then
            as_root "create /usr/local/bin and link alwaysbot into it" mkdir -p /usr/local/bin
            as_root "link alwaysbot into /usr/local/bin" ln -sf "$ALWAYSBOT" /usr/local/bin/alwaysbot
        fi
        ;;
esac
if [ "$DRY_RUN" = 1 ]; then ok "would install AlwaysBot ${VERSION}"; else ok "AlwaysBot ${VERSION} installed"; fi

# --- New versions with the system's updates ---------------------------------
#
# AlwaysBot's package source (an apt, rpm or pacman repository) makes new
# versions arrive with your system's own updates. Adding it means your
# system trusts packages signed with AlwaysBot's key for this source, so the
# script asks first, and --yes alone does not count as a yes. It offers final
# releases once there are any; the install guide says how to get betas.

# Is the source in your package manager's settings already?
has_source() {
    case "$FORMAT" in
        deb) grep -rqs "^[^#]*${PACKAGES}/" /etc/apt/sources.list /etc/apt/sources.list.d ;;
        rpm) grep -rqs "^[^#]*${PACKAGES}/" /etc/yum.repos.d /etc/zypp/repos.d ;;
        arch) grep -qs "^[^#]*${PACKAGES}/" /etc/pacman.conf ;;
    esac
}

add_source() {
    local key="${WORK}/alwaysbot.asc" entry="${WORK}/source" dir fingerprint
    if [ "$DRY_RUN" = 1 ]; then
        info "[dry run] would add ${PACKAGES} and its key ${PACKAGES}/alwaysbot.asc"
        return 0
    fi
    fetch "${PACKAGES}/alwaysbot.asc" "$key" || { warn "could not download the key; no source was added."; return 0; }
    case "$FORMAT" in
        deb)
            fetch "${PACKAGES}/apt/alwaysbot.sources" "$entry" ||
                { warn "could not download the source entry; no source was added."; return 0; }
            as_root "create /etc/apt/keyrings" install -d -m 755 /etc/apt/keyrings
            as_root "save the key packages are signed with" install -m 644 "$key" /etc/apt/keyrings/alwaysbot.asc
            as_root "add the package source to apt" install -m 644 "$entry" /etc/apt/sources.list.d/alwaysbot.sources
            ;;
        rpm)
            fetch "${PACKAGES}/rpm/alwaysbot.repo" "$entry" ||
                { warn "could not download the source entry; no source was added."; return 0; }
            dir=/etc/yum.repos.d
            [ "$PKG" = zypper ] && dir=/etc/zypp/repos.d
            as_root "trust the key packages are signed with" rpm --import "$key"
            as_root "add the package source" install -m 644 "$entry" "${dir}/alwaysbot.repo"
            ;;
        arch)
            fingerprint="$(gpg --show-keys --with-colons "$key" 2>/dev/null | awk -F: '$1 == "fpr" { print $10; exit }')"
            [ -n "$fingerprint" ] || { warn "could not read the key; no source was added."; return 0; }
            # A system whose pacman keyring was never set up cannot trust a
            # key. AlwaysBot is installed by now, so go on without it.
            if ! { as_root "add the key packages are signed with" pacman-key --add "$key" &&
                as_root "trust that key" pacman-key --lsign-key "$fingerprint"; }; then
                warn "pacman could not trust the key; no source was added. Run sudo pacman-key --init, then this script again."
                return 0
            fi
            # $1 is expanded by the inner shell, not here.
            # shellcheck disable=SC2016
            as_root "add the package source to /etc/pacman.conf" sh -c \
                'printf "\n[alwaysbot]\nServer = %s\n" "$1" >> /etc/pacman.conf' sh "${PACKAGES}/arch/stable"
            ;;
    esac
    ok "new versions now come with your system's updates"
}

case "$FORMAT" in
    deb | rpm | arch)
        if has_source; then
            ok "new versions come with your system's updates already"
        elif [ "$WITH_UPDATES" = 1 ]; then
            add_source
        elif [ "$WANT_UPDATES" = 1 ] && [ "$ASSUME_YES" = 0 ] &&
            curl -fsSIL --proto '=https' -o /dev/null "${PACKAGES}/alwaysbot.asc" 2>/dev/null &&
            ask "Get new versions with your system's updates (adds AlwaysBot's package source)?"; then
            add_source
        fi
        ;;
esac

# ---------------------------------------------------------------------------
# 5. Optional parts
# ---------------------------------------------------------------------------
#
# By default the script installs AlwaysBot and nothing else. It then looks
# at what this computer already has, prints a short found / missing list,
# and asks one question, with No as the answer if you just press Enter:
# "Set up the optional parts now?". Only a yes walks through the missing
# parts, asking before each one. Saying no is fine: AlwaysBot's welcome
# window on first start finds or offers a model, and Settings > Voice
# downloads the voice parts, so nothing here is required.
#
# --yes and runs without a terminal never install extras on their own;
# only --with-extras (all of them) or --with-ollama, --with-voice and
# --with-layer-shell (one each) do.

# Where AlwaysBot keeps its files: ALWAYSBOT_HOME if set, otherwise the
# system's usual config folder.
if [ -n "${ALWAYSBOT_HOME:-}" ]; then
    BOT_HOME="$ALWAYSBOT_HOME"
elif [ "$OS" = Darwin ]; then
    BOT_HOME="${HOME}/Library/Application Support/alwaysbot"
else
    BOT_HOME="${XDG_CONFIG_HOME:-${HOME}/.config}/alwaysbot"
fi

# --- What is here already? -------------------------------------------------
# Each check only looks; nothing is installed or started.

has_layer_shell() { ldconfig -p 2>/dev/null | grep -q 'libgtk-layer-shell\.so'; }
has_hearing() { [ -f "${BOT_HOME}/models/ggml-base.en.bin" ]; }
has_piper() { have piper && [ -f "${BOT_HOME}/models/voice.onnx" ]; }
has_ollama_model() { have ollama && ollama list 2>/dev/null | awk 'NR > 1 { print $1 }' | grep -q .; }

step "Optional parts"
missing=0
report() {   # report <label> <check> <what it is for>
    if "$2"; then
        ok "found    $1"
    else
        info "  missing  $1 ($3)"
        missing=$((missing + 1))
    fi
}
# gtk-layer-shell matters only on Linux, and the script can only install it
# where it knows the package manager.
if [ "$OS" = Linux ] && [ "$PKG" != none ]; then
    report "gtk-layer-shell" has_layer_shell "lets the pet walk on Wayland"
fi
report "speech recognition model" has_hearing "lets the bot hear you"
report "Piper and its voice" has_piper "lets the bot speak; it uses the system voice until then"
report "Ollama with a model" has_ollama_model "a brain on this computer; an API key or coding agent works too"

# The part functions below ask through part_ask: a part named with a
# --with-... flag counts as yes without asking, otherwise the question is
# asked (only in the walk-through, which itself needs your yes).
part_ask() {   # part_ask <forced 0|1> <question>
    if [ "$1" = 1 ]; then
        info "$2 yes (--with-...)"
        return 0
    fi
    ask "$2"
}

WALK=0   # 1 when you said yes to the walk-through
if [ "$missing" = 0 ]; then
    ok "everything optional is already in place"
elif [ "$WITH_OLLAMA$WITH_VOICE$WITH_LAYER_SHELL" != 000 ]; then
    info "Setting up the parts named with --with-..."
else
    info "AlwaysBot's welcome window and Settings > Voice can set these up later."
    # This one question ignores --yes on purpose: extras need --with-...
    if [ "$ASSUME_YES" = 1 ]; then
        info "Set up the optional parts now? no (--yes installs only AlwaysBot; add --with-extras for these)"
    elif ask "Set up the optional parts now?"; then
        WALK=1
    fi
fi

# A part runs when it is missing and either named with --with-... or you
# are walking through. --no-... flags turn a part off in the walk-through.
wanted() {   # wanted <forced> <allowed> <check>
    "$3" && return 1
    [ "$1" = 1 ] && return 0
    [ "$WALK" = 1 ] && [ "$2" = 1 ]
}

# --- gtk-layer-shell (Linux) ----------------------------------------------
# Pet mode on Wayland (Hyprland, Sway, GNOME, KDE) needs this library to
# let the pet sit on top of other windows and walk across the screen. The
# .deb recommends it, so apt usually installs it already.

if [ "$OS" = Linux ] && [ "$PKG" != none ] &&
    wanted "$WITH_LAYER_SHELL" "$WANT_LAYER_SHELL" has_layer_shell; then
    step "Pet mode on Wayland (gtk-layer-shell)"
    if part_ask "$WITH_LAYER_SHELL" "Install gtk-layer-shell so the pet can walk on Wayland?"; then
        case "$PKG" in
            apt) as_root "install libgtk-layer-shell0 with apt" apt-get install -y libgtk-layer-shell0 ;;
            dnf) as_root "install gtk-layer-shell with dnf" dnf install -y gtk-layer-shell ;;
            zypper) as_root "install gtk-layer-shell with zypper" zypper --non-interactive install gtk-layer-shell ;;
            pacman) as_root "install gtk-layer-shell with pacman" pacman -S --needed --noconfirm gtk-layer-shell ;;
        esac
    fi
fi

# --- Speech recognition (hearing) -----------------------------------------
# The first voice step: with a Whisper model the bot can hear you when you
# press its talk button, and answers in text. Spoken replies (Piper,
# below) and the wake word build on it. Recognition runs on this computer;
# no audio leaves it.

if wanted "$WITH_VOICE" "$WANT_VOICE" has_hearing; then
    step "Hearing you (speech recognition)"
    if part_ask "$WITH_VOICE" "Download the Whisper speech recognition model (about 150 MB)?"; then
        run mkdir -p "${BOT_HOME}/models"
        fetch_checked "$WHISPER_URL" "$WHISPER_SHA" "${BOT_HOME}/models/ggml-base.en.bin"
        ok "model in ${BOT_HOME}/models"
    fi
fi

# --- Piper (spoken replies) -----------------------------------------------
# Piper turns the bot's replies into speech, on this computer. It is two
# halves: the `piper` program (installed with pipx, from Python's package
# index as piper-tts) and a voice file. A voice without the program leaves
# the bot on the plainer system voice, so this step installs the program
# first.
#
# Careful on Debian and Ubuntu: their `piper` package is an unrelated
# gaming mouse tool with the same name. The pipx one is the right one.

if wanted "$WITH_VOICE" "$WANT_VOICE" has_piper; then
    step "A voice for spoken replies (Piper)"
    if part_ask "$WITH_VOICE" "Install Piper and the Amy voice (about 60 MB) so the bot can talk?"; then
        if ! have piper; then
            if ! have pipx; then
                case "$PKG" in
                    apt) as_root "install pipx with apt" apt-get install -y pipx ;;
                    dnf) as_root "install pipx with dnf" dnf install -y pipx ;;
                    zypper) as_root "install python3-pipx with zypper" zypper --non-interactive install python3-pipx ;;
                    pacman) as_root "install python-pipx with pacman" pacman -S --needed --noconfirm python-pipx ;;
                    brew) have brew && run brew install pipx ;;
                esac
            fi
            if have pipx || [ "$DRY_RUN" = 1 ]; then
                # pipx installs into your home folder, no root.
                run pipx install piper-tts
                # ensurepath adds pipx's folder (~/.local/bin) to your
                # shell's PATH for new terminals; this script adds it for
                # itself too, so the check at the end finds piper.
                run pipx ensurepath
                PATH="${HOME}/.local/bin:${PATH}"
            else
                warn "pipx is not available here; install it, then run: pipx install piper-tts"
            fi
        fi
        if [ ! -f "${BOT_HOME}/models/voice.onnx" ]; then
            run mkdir -p "${BOT_HOME}/models"
            fetch_checked "$PIPER_VOICE_URL" "$PIPER_VOICE_SHA" "${BOT_HOME}/models/voice.onnx"
            fetch_checked "${PIPER_VOICE_URL}.json" "$PIPER_SETTINGS_SHA" "${BOT_HOME}/models/voice.onnx.json"
            ok "voice in ${BOT_HOME}/models"
        fi
    fi
fi

# --- Ollama and a model (thinking on this computer) -----------------------
# Ollama runs language models locally, so nothing you say leaves this
# computer. The model is picked by memory, as the app's own first start
# does: gemma4:e2b (about 7 GB) under 12 GB of RAM, otherwise gemma4:e4b
# (about 10 GB). These are big downloads, and the question says so.

if wanted "$WITH_OLLAMA" "$WANT_OLLAMA" has_ollama_model; then
    step "A local model (Ollama)"
    if [ "$OS" = Darwin ]; then
        mem_kb=$(($(sysctl -n hw.memsize) / 1024))
    else
        mem_kb=$(awk '/^MemTotal:/ { print $2 }' /proc/meminfo)
    fi
    if [ "$mem_kb" -lt $((12 * 1024 * 1024)) ]; then MODEL="gemma4:e2b"; else MODEL="gemma4:e4b"; fi

    # In a dry run nothing gets installed, so remember a "yes" here to
    # still show the model step that would follow.
    ollama_ready=0
    have ollama && ollama_ready=1
    if [ "$ollama_ready" = 0 ]; then
        if [ "$OS" = Darwin ]; then
            if have brew && part_ask "$WITH_OLLAMA" "Install Ollama with Homebrew?"; then
                run brew install ollama
                run brew services start ollama
                ollama_ready=1
            elif ! have brew; then
                info "Get Ollama from https://ollama.com/download, then run: ollama pull ${MODEL}"
            fi
        else
            # Ollama's official Linux installer. It is a script from
            # ollama.com that uses sudo itself to put Ollama in /usr/local
            # and add a system service; read it first if you like:
            # https://ollama.com/install.sh
            if part_ask "$WITH_OLLAMA" "Install Ollama with its official installer from ollama.com (uses sudo)?"; then
                if [ "$DRY_RUN" = 1 ]; then
                    info "[dry run] curl -fsSL https://ollama.com/install.sh | sh"
                else
                    curl -fsSL --proto '=https' https://ollama.com/install.sh -o "${WORK}/ollama-install.sh" ||
                        die "could not download Ollama's installer."
                    run sh "${WORK}/ollama-install.sh"
                fi
                ollama_ready=1
            fi
        fi
    fi

    if [ "$ollama_ready" = 1 ] &&
        part_ask "$WITH_OLLAMA" "Download the model ${MODEL} (several GB)?"; then
        run ollama pull "$MODEL"
    fi
fi

# ---------------------------------------------------------------------------
# 6. Check the result
# ---------------------------------------------------------------------------
#
# `alwaysbot doctor` looks at everything the bot needs and ends with a
# verdict: all set, text chat ready but voice not, or something stopping
# the bot from answering. It changes nothing.

step "Checking the install (alwaysbot doctor)"
if [ "$DRY_RUN" = 1 ]; then
    info "[dry run] would run: alwaysbot doctor"
elif [ -n "$ALWAYSBOT" ] && { have "$ALWAYSBOT" || [ -x "$ALWAYSBOT" ]; }; then
    "$ALWAYSBOT" doctor || true   # doctor reports problems; they are not install failures
else
    info "The AppImage has no command line program, so doctor was skipped."
fi

case "$FORMAT" in
    dmg) start="Open AlwaysBot from Applications." ;;
    appimage)
        start="Start AlwaysBot with ${BIN_DIR}/AlwaysBot.AppImage"
        [ "$IN_MENU" = 1 ] && start="Open AlwaysBot from your app launcher, or run ${BIN_DIR}/AlwaysBot.AppImage"
        ;;
    tarball)
        start="Run ${BIN_DIR}/alwaysbot-desktop."
        [ "$IN_MENU" = 1 ] && start="Open AlwaysBot from your app launcher, or run ${BIN_DIR}/alwaysbot-desktop."
        ;;
    *) start="Open AlwaysBot from your app launcher, or run alwaysbot-desktop." ;;
esac
printf '\n%sDone.%s %s\n' "$BOLD" "$RESET" "$start"
printf 'Its welcome window helps you pick who answers: a model on this computer, an API key or a coding agent.\n'
printf 'Guide: https://docs.alwaysbot.org/install/\n'
