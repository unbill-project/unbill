---
core.desc: The GitHub Actions build, release, package, and version-management design.
core.name: CI/CD Pipeline
core.category:
  - core.concept
core.belongs:
  - distribution-and-release
---

The CI/CD pipeline separates verification, artifact building, GitHub release publishing,
package-manager publishing, and image publishing.
Entry-point workflows are thin orchestrators.
Reusable workflows hold the build and release logic.

The Rust package job calls `rust.yml` to test the native binding and FFI adapter,
check that the native `unbill` dependency graph excludes UniFFI, and package its
library dependency closure with Cargo. Packaging captures the license catalog
and verifies standalone archives. Calls from ordinary CI only verify packages.

```mermaid
flowchart TB
    subgraph GitHub[".github"]
        Workflows["workflows/"]
        Aur["aur/ package definitions"]
        Homebrew["homebrew/ install scripts"]
    end

    Workflows --> CI["ci.yml"]
    Workflows --> Build["build.yml"]
    Workflows --> Release["release.yml"]
    Workflows --> ReleaseAur["release-aur.yml"]
    Workflows --> ReleaseBrew["release-homebrew.yml"]
    Workflows --> Nightly["nightly.yml"]
    Workflows --> Version["version.yml"]

    ReleaseAur --> Aur
    ReleaseBrew --> Homebrew
```

```mermaid
flowchart LR
    Nightly["nightly.yml"]
    Version["version.yml"]
    Build["build.yml"]
    Release["release.yml"]
    GitHubRelease["GitHub release"]
    AurRelease["release-aur.yml"]
    BrewRelease["release-homebrew.yml"]
    Ghcr["GHCR image"]
    Cachix["Cachix binary cache"]

    Nightly --> Build
    Version --> Build
    Build --> Release
    Build --> Ghcr
    Build --> Cachix
    Release --> GitHubRelease
    GitHubRelease --> AurRelease
    GitHubRelease --> BrewRelease
```

`ci.yml` runs on pushes to `main` and pull requests targeting `main`.
It sets warnings as errors.
It runs five parallel jobs:
Sirno lake and anchor validation,
lint through `prek run --all-files`,
Clippy for the workspace excluding `unbill-tauri`,
tests for the workspace excluding `unbill-tauri`,
and Rust library package verification through `rust.yml`.
Clippy explicitly enables `arithmetic_side_effects`, `indexing_slicing`,
`string_slice`, `unwrap_used`, `expect_used`, `panic`, `unreachable`, and `todo`.
The warnings-as-errors policy makes findings from these lints fail CI.
Clippy and test jobs fetch locked dependency sources before compilation so
the offline unbill-license generator can inspect packages for all platforms.
The isolated build-info consumer test starts with a copy of the workspace
lockfile so it can build offline with the same cached dependency versions.
Binary and Tauri build jobs also fetch locked sources before compilation. Apple
and Docker frontend build entry points perform the same preparation. Nix source
filtering retains the root license files required by the embedded project entry.

`build.yml` is reusable and also manually dispatchable.
It accepts a tag used for Docker image tagging.
It builds CLI, TUI, and daemon binaries for Linux x86_64,
macOS aarch64,
and Windows x86_64.
Each platform uses a target-specific Rust cache.
Artifacts use predictable names:
`unbill-cli-{platform}`,
`unbill-tui-{platform}`,
and `unbill-daemon-{platform}`,
with `.exe` kept on Windows.
Unix builds also produce `.tar.gz` archives per binary
(used by Homebrew formula generation).

The same build workflow builds Tauri desktop bundles for Linux and Windows.
For macOS it calls `build-apple-dmg.yml`, which builds the Swift Catalyst app for Apple Silicon.
The call is gated by `build_apple_dmg`, defaulting to false and enabled by nightly and version releases.
The DMG workflow has only a reusable-workflow trigger; ordinary CI and direct manual build runs skip it.
Nightly builds publish an ad-hoc signed `unbill-macos-aarch64.dmg` directly.
Version builds stage the unsigned Catalyst app as a ZIP and the three raw
Apple Silicon tools in separate `unsigned-macos-*` artifacts. The release
collector only sees the signed copies under the usual public filenames.

The Tauri build checks out Git LFS,
installs Rust with the WASM target,
installs Linux GTK and WebKit dependencies on Linux,
installs Trunk,
installs the Tauri CLI,
runs the Tauri action for `crates/unbill-tauri`,
renames bundle outputs to `unbill-{platform}.{ext}`,
and uploads them as platform artifacts.
The Tauri action receives `TAURI_SIGNING_PRIVATE_KEY` and
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` from repository secrets
so it signs installers and generates `.sig` signature files.
Artifact renaming preserves compound signature extensions such as `.exe.sig` and
`.msi.sig`, keeping each signature paired with its installer. Windows prefers a
signed NSIS `.exe` pair and falls back to a signed `.msi` pair; a missing pair
fails packaging rather than silently omitting the updater manifest.
On Windows the build generates `latest.json` from the matching signature file
and the release tag,
containing the version, download URL, and signature
for the `windows-x86_64` platform.
`latest.json` is uploaded alongside the platform artifacts.

The Android build job also lives in `build.yml`.
The Android job installs Java,
the Android SDK,
the NDK,
Rust Android targets,
Trunk,
and Tauri CLI,
then initializes the Android project and uploads APK and AAB artifacts.
SDK setup requests only `platform-tools`; the obsolete `tools` package is excluded.
A separate step installs the pinned NDK, build tools, and Android platform.
CI does not build the Tauri iOS app or publish an IPA.

The Nix job builds all flake packages (`unbill-cli`, `unbill-tui`, `unbill-daemon`, `unbill-tauri`)
and pushes them to the `unbill` Cachix binary cache.
The shared Cargo source filter retains SQL migrations, the About page's
`crates/unbill-about/content.json` and root `unbill-icon.svg` assets, and the
macOS `macos-info.plist` files for the daemon and server alongside Rust build inputs.
Diesel and the About UI embed their files during compilation; the macOS linker
embeds the plist files into the corresponding binaries.
Nix users who add `unbill.cachix.org` as a substituter
get pre-built binaries without local compilation.

The Docker job builds and pushes the server image to GHCR.
It tags the image with the workflow tag input and `latest`.

`release.yml` publishes a GitHub release from all `binaries-*` artifacts.
It uploads `unbill-*` binaries and `latest.json` (the Tauri updater manifest) as release assets.
It marks releases as latest only when they are not prereleases.
The Windows desktop app checks `/releases/latest/download/latest.json` for updates,
so the latest non-prerelease always carries the current updater manifest.
AUR and Homebrew jobs depend on the GitHub release job (`needs: github`)
so that release assets exist before package managers attempt to download them.
It delegates package publishing to AUR and Homebrew workflows when their package arrays are non-empty.

`release-aur.yml` publishes one AUR package per matrix entry.
It derives `pkgver` from the tag by stripping a leading `v` and replacing hyphens with dots.
It writes the exact GitHub release tag into `_tag` separately from `pkgver`,
so stable `v*` tags and nightly hyphenated tags resolve the correct release asset URLs.
It resets `pkgrel` to 1,
then uses `jbouter/aur-releaser` with `AUR_SSH_KEY`.

The repository carries stable and nightly AUR package definitions for CLI,
TUI,
desktop,
and daemon packages.
Nightly packages provide and conflict with their stable counterparts.
Binary packages install raw release binaries into `/usr/bin`.
Desktop packages consume the Tauri-produced Debian bundle and declare GTK and WebKit runtime dependencies.

`release-homebrew.yml` updates the existing `unbill-project/homebrew-tap`
formulae and cask together. The latest stable GitHub release must match
the requested tag. Its macOS asset digests must match the signing job,
and the Linux archives must have SHA-256 digests. The cask records the
app version and build number. A single push preserves tap service definitions,
dependency declarations, tests and stable release checks. Nightlies skip this job.

`nightly.yml` runs at midnight UTC and by manual dispatch.
Before building, it compares the triggering commit's Git tree with the tree
at the newest timestamped nightly tag. If the trees match, it skips the build
and release. If no nightly tag exists or the trees differ, it calls the reusable
build workflow, then publishes a prerelease targeting nightly AUR packages.
The new `nightly-YYYYMMDD-HHMMSS` tag points to the commit that was built.

`version.yml` accepts stable `vX.Y.Z` tag pushes matching the workspace version
and a commit on `main`. A dedicated GitHub-hosted macOS job signs the staged
app, CLI, TUI, daemon and DMG in the `macos-signing` environment. Only the
signing step receives Apple credentials. The administrator provisions an
encrypted keychain containing only the notarization profile. On the runner,
the job unlocks a temporary copy, imports one Developer ID Application identity
and removes the keychain on exit. The raw App Store Connect key stays on the
administrator’s Mac. Apple must accept the submissions and Gatekeeper must
accept both the stapled app and the stapled image.
The job returns a manifest of all seven macOS files and their hashes.
The GitHub release job checks this manifest before publishing. Stable AUR
and Homebrew publication follow the GitHub release. The CI lint job runs
release tests without signing credentials.

Versions are managed by `cargo release`.
`release.toml` disables local crates.io publishing by `cargo release`,
uses one shared workspace version,
and emits a single workspace tag `v{version}`.
Workspace crates inherit the version from `[workspace.package]` in `Cargo.toml`.

`rust.yml` also runs directly on `v*` tag pushes and manual dispatch.
It verifies the release tag against every selected library's shared version
before packaging. The publish job depends on successful tests and archive
verification, runs for version-tag pushes or a `release/crates-v{version}`
recovery branch, and uses the `crates-io`
environment. Its upload step receives the `CARGO_REGISTRY_TOKEN` secret;
missing credentials fail with a setup message. Manual dispatch only verifies.
Release runs for the same ref are serialized without cancelling an active upload.
The Rust publisher resumes after a partial upload by checking registry versions
and honors crates.io's retry time when its new-crate rate limit is reached.

`python.yml` builds and tests the platform wheels described by `python-bindings`.
It runs independently on the same `v*` tag pushes as `version.yml`, and checks
that the tag matches the workspace version before building. Relevant main pushes,
pull requests, and manual runs build and test without publishing.
The Linux build uses manylinux_2_28; macOS and Windows use native hosted runners.
Platform repair tools bundle external libraries before installed-wheel tests.
All wheel jobs must succeed before the separate PyPI publishing job runs.
Only that job has `id-token: write`; it uses the `pypi` environment and the
official PyPA publishing action. Trusted Publishing runs in this top-level
workflow rather than the reusable GitHub-release workflow.

The Swift Apple iOS app is built unsigned by `build-apple-ios.yml` on macOS CI.
Nightly and version releases enable `build_apple_ios`; manual builds can opt in.
The Rust build script's `--ios-only` option builds the device slice and generates
Swift bindings. Xcode builds Release for generic iOS with signing disabled.
The workflow packages `Payload/unbill.app` as `unbill-apple-ios.ipa` in a
`binaries-apple-ios-aarch64` artifact, collected by the GitHub release workflow.
Users sign the IPA themselves for sideloading. No signing secrets are required.

`apple-bindings.yml` verifies the shared UniFFI interface on relevant pull requests,
main pushes, and manual runs without publishing. It builds iOS device, Simulator,
and Mac Catalyst libraries and their matching Swift bindings and headers.
Swift compile checks accept in-process construction on every variant, accept RPC
construction on Catalyst, and require RPC construction to fail on iOS.
Mobile dependency checks reject the desktop RPC dependencies.

Apple Bindings also generates the app project and runs its window-appearance
regression tests on an iPhone Simulator, compiling the complete app along with
the tests. This checks theme changes while a settings controller is presented.
