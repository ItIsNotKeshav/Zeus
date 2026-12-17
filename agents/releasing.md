# Releasing

## Full checks (before a release only)

Run these locally before tagging, never as routine checks on the
maintainer's machine. Fix any failure before tagging.

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-targets
cargo test --locked --all-targets --all-features
RUSTDOCFLAGS='-D warnings' cargo doc --locked --all-features --no-deps
```

## Releasing Zeus

Zeus updates itself from this fork's GitHub releases (`updates::CONFIG`,
repository `ItIsNotKeshav/Zeus`), verified against its own key
(`assets/zeus-update-public-key.hex`), never ZapFast's. Installed copies
check once a day, offer the newest release, and install it on **Restart to
update**. Copies older than 0.19.1 have updates switched off and need the
installer once by hand.

Release only when the maintainer asks ("release it", "ship an update", "send
it to my friends"). Changes still go to `main` one commit at a time as usual;
a release bundles whatever is there. When asked:

1. Bump `version` in `Cargo.toml`, and the `name = "zeus"` entry in
   `Cargo.lock` to the same number (the build runs `--locked`). It must be
   above the latest release (`gh release list --repo ItIsNotKeshav/Zeus`), or
   installed copies ignore it: the patch number for fixes (0.19.1 to
   0.19.2), the minor one for new features (0.19.2 to 0.20.0). A merge from
   upstream may move the version; keep it above Zeus's latest release all the
   same. Leave ZapFast's Flatpak metainfo, docs site and AUR files alone.
2. Write `packaging/release-notes/zeus-v<version>.md`. It becomes the release
   page that the app's **Release notes** link opens, so write it for the
   people using Zeus: a sentence or two of summary, then **New** and
   **Fixed** lists of what they will notice, in plain words, taken from
   `git log v<previous>..HEAD`. Leave out internal changes. No em dashes.
   Publishing refuses to run without it. End with a **Thanks** section that
   names everyone who made something in the release with a plain mention,
   `Rathnam S (@RathnamS089) made ...`, the maintainer included
   (`@ItIsNotKeshav`). GitHub builds the release page's Contributors list
   from plain `@login` mentions only: a mention inside a link,
   `[@login](https://github.com/login)`, does not count. Every other `@word`
   (`@all`, `@` keys) goes in backticks, or GitHub lists it as a person.
3. Commit both as "Release Zeus <version>" and push `main`.
4. Run `packaging\windows\build-zeus.cmd publish` (or
   `bash packaging/windows/publish-zeus.sh` from Git Bash; nothing is built on
   this PC). It checks the notes, a clean tree, the commit on `origin/main`
   and the version above the latest release, pushes tag `v<version>` and
   starts `.github/workflows/zeus-release.yml` on it.
5. The workflow (about 45 minutes, more while signing waits) builds every
   platform on GitHub's machines: the Windows installer, Linux (x86_64 and
   aarch64: `.tar.gz`, `.deb`, `.rpm` for Fedora and openSUSE, `.AppImage`)
   and macOS (universal `.dmg`, ad-hoc signed, so Gatekeeper wants
   right-click, Open once). Its packages come from `zeus.native-packages.yaml`,
   apart from ZapFast's `native-packages.yaml`. Then:
   - With `SIGNPATH_API_TOKEN` set, SignPath signs `zeus.exe` and then the
     installer (`CODE_SIGNING.md`). Each request waits for the maintainer to
     approve it on SignPath's site; say so when starting a release.
   - With `ZEUS_LINUX_SIGNING_KEY` set, `packaging/linux/make-repository.sh`
     signs the RPMs and makes the apt and dnf repository, which the
     `repository` job force-pushes to `ZEUS_PACKAGES_REPO` (served by its
     Pages) with `ZEUS_PACKAGES_DEPLOY_KEY`.
   - Only after every signature, `checksums.txt` (installer, tarballs, DMG)
     is signed with `ZEUS_UPDATE_SIGNING_KEY`, the secret holding
     `~/.zeus/update-signing-key.pem`; the run fails without it. A signature
     changes its file, so checksums made earlier would fail every update.
   - The release is made as a draft, filled, then published as the latest,
     so installed copies never see it half done.
   `dry_run` (from the Actions tab, on any branch) builds and signs without a
   release or a push; try it after changing the workflow.
6. Check it: `gh release view v<version> --repo ItIsNotKeshav/Zeus` must list
   every platform's files, `checksums.txt.sig`, and not be a draft or a
   prerelease. Give the maintainer the release's URL, and say what was not
   tried (an update is only seen working once the next release reaches an
   installed copy; the Linux and macOS builds have never been run by us).

Keep a backup of the update signing key: without it no installed copy
accepts another update. The Linux GPG key matters as much to anyone who added
the repository. Renaming the repository also stops updates, since download
links must match `updates::CONFIG` exactly. ZapFast's `release.yml` skips the
fork, so the `v*` tag builds nothing; `zeus-build.yml`'s `zeus-v*` tags are
separate prerelease builds that the updater never reads.

## Upstream ZapFast releases

Upstream's process, kept for merges. Not used for Zeus; leave its files alone.

Never use em dashes in user-facing writing, including release titles, release
notes, and agent responses. Use commas, colons, parentheses, or full stops.

Before writing release notes, read the previous two stable releases of
`../spotifast` and match their style: a short plain-language summary, `New`
and `Fixed` sections with bold user-facing results, a `Thanks` section, and
a full-changelog link. Credit who did what on the relevant item, with issue
or PR numbers, and acknowledge reporters separately from implementers.
Include screenshots or short videos of the main features, especially Omarchy
theme integration when relevant. Capture only synthetic offline demo content,
never real chats. Upload the media as assets of the GitHub release and link
those URLs from the notes; never commit screenshots or recordings to the
repository. Verify every media link and do not leave generated notes
in place. Describe known limitations honestly.

Do not cut a release for every fix. Work accumulates on `main` until
there is something substantial to announce: a feature, or a batch of
fixes worth a changelog entry. Five patch releases in a day is what this
rule exists to prevent. The exception is a regression in something just
released, which goes out as soon as it is fixed.

A release is not finished when the tag is pushed. Do these in order:

1. From a clean, up-to-date `main`, bump `version` in `Cargo.toml`, add the
   release to the `<releases>` list in the Flatpak metainfo, and update
   `Cargo.lock` with a build. Write the release notes, in the style above, to
   `packaging/release-notes/vX.Y.Z.md`: the release workflow publishes that
   file as the release description, and a stable tag without it fails. Link
   screenshots at the release's asset URLs
   (`https://github.com/crmne/zapfast/releases/download/vX.Y.Z/NAME.png`).
   Run the full checks, commit, and push `main`. Before tagging, verify the
   release commit is reachable from `origin/main` so the binaries report the
   right version and the release contains the canonical history.
2. Tag `vX.Y.Z` and push the tag. Wait for every platform build, artifact,
   and `checksums.txt`.
3. Upload the screenshots to the release as assets with the names the notes
   link, then open the published release and check the text, every image,
   and every download link. Never leave generated placeholder notes.
4. After the release files exist, update both `zapfast_version` in
   `docs/_config.yml` and the version menu in `docs/_data/versions.yml`.
   The menu lists only the current version, which points to `/download/`,
   and the Changelog link; do not add older versions to it. Never point the
   download page at files that do not exist yet. Set `release_asset_prefix` to
   `zapfast` and `release_app_name` to `ZapFast` only once those assets exist.
5. Update the AUR packages from the templates in `packaging/arch/`. The shared
   packaging workflow generates versions, hashes and `.SRCINFO` after the
   release exists, and publishes when `PUBLISH_AUR` and the required secrets
   are configured. Otherwise use `native-packages` to build, stage,
   review and publish the generated recipes; see `PACKAGING.md`. Validate
   native builds with `makepkg -f`. A recipe-only `zapfast-git` change does
   not require an application release.
