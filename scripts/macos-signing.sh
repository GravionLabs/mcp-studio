#!/usr/bin/env bash
# macOS code signing and notarization helpers for the build job of .github/workflows/ci.yml (#312).
#
#   macos-signing.sh plan
#       Reads the APPLE_* environment and prints `sign=<true|false>` (GITHUB_OUTPUT format) plus a log
#       line on stderr. Signing and notarization need all six secrets:
#         APPLE_CERTIFICATE (base64 .p12), APPLE_CERTIFICATE_PASSWORD, APPLE_SIGNING_IDENTITY,
#         APPLE_API_ISSUER, APPLE_API_KEY (key id), APPLE_API_KEY_CONTENT (text of the .p8).
#       Without the complete set the build is unsigned with a warning; with
#       MCP_STUDIO_REQUIRE_SIGNING=true (a release run) that is an error instead, so no unsigned macOS
#       bundle is ever published.
#
#   macos-signing.sh verify <app>
#       codesign --verify --deep --strict on the app, the hardened runtime on every executable in
#       Contents/MacOS (the app and its sidecars), spctl (Gatekeeper) and xcrun stapler validate.
#
# See CONTRIBUTING.md, "Releases".
set -euo pipefail

readonly SECRETS=(
  APPLE_CERTIFICATE
  APPLE_CERTIFICATE_PASSWORD
  APPLE_SIGNING_IDENTITY
  APPLE_API_ISSUER
  APPLE_API_KEY
  APPLE_API_KEY_CONTENT
)

plan() {
  local name missing=()
  for name in "${SECRETS[@]}"; do
    [[ -n "${!name:-}" ]] || missing+=("$name")
  done
  if [[ ${#missing[@]} -eq 0 ]]; then
    echo "macOS bundle will be signed and notarized" >&2
    echo "sign=true"
    return 0
  fi
  if [[ "${MCP_STUDIO_REQUIRE_SIGNING:-}" == true ]]; then
    echo "::error::A release must sign and notarize the macOS bundle, but these secrets are missing: ${missing[*]}" >&2
    return 1
  fi
  echo "::warning::macOS bundle will be UNSIGNED, these secrets are missing: ${missing[*]}" >&2
  echo "sign=false"
}

verify() {
  local app=${1:?usage: macos-signing.sh verify <app>} bin
  [[ -d "$app" ]] || {
    echo "not an app bundle: $app" >&2
    return 1
  }
  codesign --verify --deep --strict --verbose=2 "$app"
  # Tauri signs the sidecars (externalBin) with the app; notarization needs the hardened runtime on each.
  for bin in "$app"/Contents/MacOS/*; do
    [[ -f "$bin" ]] || continue
    codesign --verify --strict "$bin"
    codesign -dv "$bin" 2>&1 | grep -q 'flags=.*runtime' || {
      echo "no hardened runtime: $bin" >&2
      return 1
    }
  done
  spctl -a -vv --type execute "$app"
  xcrun stapler validate "$app"
}

case "${1:-}" in
  plan) plan ;;
  verify)
    shift
    verify "$@"
    ;;
  *)
    echo "usage: macos-signing.sh plan | verify <app>" >&2
    exit 2
    ;;
esac
