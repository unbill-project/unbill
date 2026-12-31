#!/usr/bin/env bash
# Configure the protected GitHub environment from an administrator’s terminal.
set -euo pipefail
set +x

repo=unbill-project/unbill
environment=macos-signing
api="repos/$repo/environments/$environment"
secrets=(MACOS_CERTIFICATE_P12_BASE64 MACOS_CERTIFICATE_PASSWORD
         MACOS_NOTARY_KEYCHAIN_BASE64 MACOS_NOTARY_KEYCHAIN_PASSWORD)
mode=${1:---check}

fail() { echo "$1" >&2; exit 1; }

if [[ "$mode" == --configure && $# == 3 ]]; then
  [[ $(uname -s) == Darwin ]] || fail "Run setup on macOS with Xcode installed."
  [[ -t 0 ]] || fail "Use an interactive terminal for the certificate password and API identifiers."
  [[ -s "$2" && -s "$3" ]] || fail "Provide a password-protected P12 and an App Store Connect P8 file."
  [[ $(gh api "repos/$repo" --jq .permissions.admin) == true ]] || fail "Repository admin access is required."
elif [[ "$mode" != --check || $# -gt 1 ]]; then
  fail "Usage: bash $0 --check | --configure /path/to/identity.p12 /path/to/AuthKey.p8"
fi

exists=$(gh api --paginate "repos/$repo/environments" --jq '.environments[].name')
if ! grep -Fxq "$environment" <<< "$exists"; then
  [[ "$mode" == --configure ]] || fail "Missing GitHub environment $environment."
  gh api --method PUT "$api" --silent \
    -F 'deployment_branch_policy[protected_branches]=false' \
    -F 'deployment_branch_policy[custom_branch_policies]=true'
fi

# Never weaken an existing deployment policy or remove approval requirements.
[[ $(gh api "$api" --jq .deployment_branch_policy.custom_branch_policies) == true ]] ||
  fail "Select deployment branches and tags for $environment in GitHub settings first."
policies() {
  gh api --paginate "$api/deployment-branch-policies" --jq '.branch_policies[] | [.type,.name] | join(":")'
}
rules=$(policies)
if [[ -z "$rules" && "$mode" == --configure ]]; then
  gh api --method POST "$api/deployment-branch-policies" --silent -f type=tag -f name='v*'
  rules=$(policies)
fi
[[ "$rules" == 'tag:v*' ]] || fail "Require exactly one deployment rule allowing only tags matching v*."

if [[ "$mode" == --configure ]]; then
  umask 077
  read -r -p "App Store Connect team key ID: " key_id
  read -r -p "App Store Connect issuer UUID: " issuer
  [[ -n "$key_id" && -n "$issuer" ]] || fail "Both App Store Connect identifiers are required."

  # Build a dedicated profile. No personal keychain is copied to GitHub.
  work=$(mktemp -d)
  profile="$work/notary.keychain-db"
  cleanup() {
    if [[ -f "$profile" ]]; then security delete-keychain "$profile"; fi
    rmdir "$work"
  }
  trap cleanup EXIT
  password=$(openssl rand -hex 32)
  security create-keychain -p "$password" "$profile"
  security unlock-keychain -p "$password" "$profile"
  xcrun notarytool store-credentials unbill-notary --keychain "$profile" \
    --key "$3" --key-id "$key_id" --issuer "$issuer" --validate
  security lock-keychain "$profile"

  # Each Base64 payload must fit in a 48 KiB Actions secret.
  for file in "$2" "$profile"; do
    [[ $(wc -c < "$file") -le 36864 ]] || fail "The P12 or notary keychain exceeds the GitHub secret size limit."
  done
  set_secret() { gh secret set "$1" --repo "$repo" --env "$environment"; }
  echo "Enter the P12 password when prompted."
  set_secret MACOS_CERTIFICATE_PASSWORD
  base64 < "$2" | tr -d '\n\r' | set_secret MACOS_CERTIFICATE_P12_BASE64
  printf '%s' "$password" | set_secret MACOS_NOTARY_KEYCHAIN_PASSWORD
  base64 < "$profile" | tr -d '\n\r' | set_secret MACOS_NOTARY_KEYCHAIN_BASE64
fi

names=$(gh secret list --repo "$repo" --env "$environment" --json name --jq '.[].name')
for name in "${secrets[@]}"; do
  grep -Fxq "$name" <<< "$names" || fail "Missing $environment secret $name."
done
echo "Verified $environment tag policy and all four secret names."
