# Package repositories

apt, dnf, zypper and pacman can get AlwaysBot from
`https://docs.alwaysbot.org/packages/`, so new versions come with a
system's own updates. What users do is in
[docs/install.md](../../docs/install.md#updates-with-your-system); this page
is about running it.

## How it works

`.github/workflows/docs.yml` publishes the documentation site. Each time, it
also:

1. runs `collect-packages.sh`, which downloads the newest published
   release's `.deb`, `.rpm` and Arch Linux package and checks them against
   `SHA256SUMS` and its cosign signature from the release workflow;
2. runs `build-repository.sh`, which makes and signs the repositories;
3. publishes them with the site, under `/packages/`.

A published release starts that by itself: the release workflow does when
its files are attached, and `package-repositories.yml` does when a release
is published or taken away. Nothing is kept between runs, so running the
Documentation workflow by hand always repairs the repositories.

There are two channels. `stable` has the newest final release (until the
first one is out, the newest release of any kind), and `beta` has the newest
release, betas included. Each offers one version; older ones stay on the
releases page.

If a package's signature or checksum is wrong, the run stops and the site
stays as it was.

## Setting it up, once

The repositories are signed with a key of their own. Until it exists the
site is published without them. The key lives in a GitHub environment that
only the `main` branch may use. Make it in the repository's settings, under
**Environments**: **New environment**, the name `package-signing`, then under
**Deployment branches and tags** pick **Selected branches and tags** and add
`main`. Then, on your own computer, signed in to `gh`:

```sh
packaging/repository/new-key.sh
```

It stores the secret half as the environment's secret `PACKAGES_GPG_KEY` and
leaves a backup in your home folder; move that somewhere safe and offline.
Then run the Documentation workflow on `main` (or publish a release), and
check that <https://docs.alwaysbot.org/packages/alwaysbot.asc> answers.

## If the key leaks or is lost

Delete the secret, run `new-key.sh` again and run the Documentation
workflow. Everyone who added the source has to add it again, because their
systems refuse packages signed with another key. Say so in the release
notes, and in a security advisory when the key leaked.

## Trying it locally

With the packages in `in/stable` and `in/beta`, and a throwaway key:

```sh
export GNUPGHOME="$(mktemp -d)"
gpg --batch --passphrase '' --quick-generate-key Test rsa4096 sign never
packaging/repository/build-repository.sh in out/packages http://localhost:8000/packages
python3 -m http.server --directory out
```
