# Signing macOS releases

A `vX.Y.Z` tag on a commit reachable from `main` starts the stable release workflow. The tag must match the workspace version. Only the signing job uses the `macos-signing` environment. It runs on a fresh GitHub-hosted macOS runner. Pull requests, manual builds and nightly builds do not need Apple credentials.

## Provision the environment

A repository administrator needs a password-protected PKCS#12 file containing exactly one Developer ID Application identity with its private key for team `BB577FKUK4`, and a team App Store Connect API key authorized for notarization. Have the API key ID and issuer UUID ready. Keep both files outside the checkout. The macOS keychain profile used for local notarization stays on its Mac.

1. Protect version tags in a GitHub tag ruleset. Limit creation to release maintainers and disallow updates and deletion. Review changes to release workflows and scripts before tagging.
1. Sign in to GitHub CLI as a repository administrator. From the project root, run the helper below. It creates the [signing environment](https://github.com/unbill-project/unbill/settings/environments) if absent, checks that its only deployment rule allows tags matching `v*`, and sets the five environment secrets. Existing reviewers are preserved.
1. If the environment already allows branches or has different tag rules, correct those settings before retrying. For additional approval, add required reviewers and prevent self-review.

```sh
bash .github/release/configure-macos.sh --configure /secure/identity.p12 /secure/AuthKey.p8
bash .github/release/configure-macos.sh --check
```

The first command prompts for the certificate password, API key ID and issuer ID. Rerunning it replaces the five signing secrets. The read-only check verifies deployment rules and secret names. Apple validates the credentials during signing.

| Environment secret | Value |
| --- | --- |
| `MACOS_CERTIFICATE_P12_BASE64` | Base64 of the password-protected Developer ID identity |
| `MACOS_CERTIFICATE_PASSWORD` | PKCS#12 password |
| `APPLE_API_KEY_P8_BASE64` | Base64 of the App Store Connect private key |
| `APPLE_API_KEY_ID` | App Store Connect team API key ID |
| `APPLE_API_ISSUER_ID` | Issuer UUID for the team key |

The existing `HOMEBREW_TOKEN` needs contents write access to `unbill-project/homebrew-tap`. Keep it separate from the signing credentials.

## Verify a release

Run `python3 -B -m unittest discover -s .github/release -v` with Python 3.11 or newer for offline checks. Use the normal `cargo release` process for the next version. A test tag triggers real publishing to multiple registries.

The signing step imports the identity into a temporary keychain, signs the Catalyst app and the three tools, then submits them together to Apple. It staples the app ticket before creating the disk image. The signed disk image has a separate notarization and ticket. The job deletes the keychain and temporary key files on exit.

The GitHub release consumes the canonical DMG, the three executables and their three tarballs only after all seven SHA-256 digests match the signing job. Homebrew compares the published digests to the same manifest and updates the existing cask and formulae in one commit. The `-signed` suffix was specific to the 0.0.10 reissue.

If signing fails, check the job log for the missing credential, rejected team identity or Apple submission ID. After correcting the problem, rerun the failed jobs on the same tag. If only the tap update failed, verify that the tag is still the latest stable release before rerunning that job.
