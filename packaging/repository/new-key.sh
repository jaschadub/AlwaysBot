#!/usr/bin/env bash
# Makes the key that signs the package repositories. Run once, by the
# project's owner, on their own computer:
#
#   packaging/repository/new-key.sh
#
# It creates a key of its own (nothing is added to your GnuPG keyring),
# stores the secret half as the secret PACKAGES_GPG_KEY of the repository's
# environment "package-signing" through the GitHub command line program (gh), and leaves a
# backup in ~/alwaysbot-packages-key.asc. Move that file somewhere safe and
# offline: whoever has it can sign packages as AlwaysBot, and without it a
# lost key means every user has to add a new one by hand.
set -euo pipefail

repo="${REPOSITORY:-jaschadub/AlwaysBot}"
backup="${HOME}/alwaysbot-packages-key.asc"
command -v gpg > /dev/null || { echo "gpg is not installed (sudo apt install gnupg)" >&2; exit 1; }
command -v gh > /dev/null || { echo "gh is not installed (https://cli.github.com)" >&2; exit 1; }
gh auth status > /dev/null || { echo "Sign in first: gh auth login" >&2; exit 1; }
[ ! -e "$backup" ] || { echo "$backup exists already; not making another key" >&2; exit 1; }
environment=package-signing
if ! gh api "repos/$repo/environments/$environment" > /dev/null 2>&1; then
    echo "$repo has no environment \"$environment\" yet. Make it first, for the branch main" >&2
    echo "only, as packaging/repository/README.md says." >&2
    exit 1
fi
if { gh secret list --repo "$repo"; gh secret list --repo "$repo" --env "$environment"; } | grep -q '^PACKAGES_GPG_KEY\b'; then
    echo "$repo already has a PACKAGES_GPG_KEY. Replacing it would lock out everyone" >&2
    echo "who added the packages; delete the secret first if you mean to." >&2
    exit 1
fi

GNUPGHOME="$(mktemp -d)"
export GNUPGHOME
trap 'gpgconf --kill gpg-agent; rm -rf "$GNUPGHOME"' EXIT

# RSA, because every supported apt, rpm and pacman reads it. No end date: an
# expired key would stop everyone's updates.
gpg --batch --quiet --passphrase '' --quick-generate-key 'AlwaysBot packages' rsa4096 sign never
(umask 077 && gpg --batch --armor --export-secret-keys > "$backup")
gh secret set PACKAGES_GPG_KEY --repo "$repo" --env "$environment" < "$backup"

echo
echo "Stored as the secret PACKAGES_GPG_KEY of the environment $environment of $repo."
echo "Backup: $backup (move it somewhere safe and offline)"
echo "Fingerprint: $(gpg --list-keys --with-colons | awk -F: '$1 == "fpr" { print $10; exit }')"
