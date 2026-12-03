#!/usr/bin/env bash
# Tests of `scripts/macos-signing.sh plan` (#312). Runs on any OS: bash scripts/macos-signing.test.sh
# The conditions are single-quoted on purpose: `expect` evaluates them after each run.
# shellcheck disable=SC2016
set -uo pipefail

script="$(dirname "${BASH_SOURCE[0]}")/macos-signing.sh"
failures=0

# Runs `plan` in a clean environment with the given NAME=value pairs; sets $out, $err and $status.
run_plan() {
  local errfile
  errfile="$(mktemp "${TMPDIR:-/tmp}/macos-signing-test.XXXXXX")"
  out="$(env -i PATH="$PATH" "$@" bash "$script" plan 2>"$errfile")"
  status=$?
  err="$(cat "$errfile")"
  rm -f "$errfile"
}

expect() {
  local label=$1 condition=$2
  if eval "$condition"; then
    echo "ok   $label"
  else
    echo "FAIL $label: $condition (status=$status out='$out' err='$err')"
    failures=$((failures + 1))
  fi
}

all=(
  APPLE_CERTIFICATE=Y2VydA==
  APPLE_CERTIFICATE_PASSWORD=secret
  "APPLE_SIGNING_IDENTITY=Developer ID Application: GravionLabs (TEAMID1234)"
  APPLE_API_ISSUER=00000000-0000-0000-0000-000000000000
  APPLE_API_KEY=ABCDEF1234
  "APPLE_API_KEY_CONTENT=-----BEGIN PRIVATE KEY-----"
)

run_plan "${all[@]}"
expect "all secrets: signed" '[[ $status -eq 0 && $out == "sign=true" ]]'

run_plan "${all[@]}" MCP_STUDIO_REQUIRE_SIGNING=true
expect "all secrets on a release: signed" '[[ $status -eq 0 && $out == "sign=true" ]]'

run_plan
expect "no secrets: unsigned" '[[ $status -eq 0 && $out == "sign=false" ]]'
expect "no secrets: warns" '[[ $err == *"::warning::"*APPLE_CERTIFICATE* ]]'

run_plan MCP_STUDIO_REQUIRE_SIGNING=true
expect "no secrets on a release: fails" '[[ $status -ne 0 && -z $out ]]'
expect "no secrets on a release: names the secrets" '[[ $err == *"::error::"*APPLE_API_KEY_CONTENT* ]]'

# Each secret alone is required: a set with one missing (or empty) never signs.
for i in "${!all[@]}"; do
  name="${all[$i]%%=*}"
  partial=("${all[@]:0:$i}" "${all[@]:$((i + 1))}")
  run_plan "${partial[@]}" MCP_STUDIO_REQUIRE_SIGNING=true
  expect "without $name on a release: fails" '[[ $status -ne 0 && $err == *"$name"* ]]'
  run_plan "${partial[@]}" "$name="
  expect "empty $name on a dispatch: unsigned" '[[ $status -eq 0 && $out == "sign=false" && $err == *"$name"* ]]'
done

run_plan "${all[@]}" MCP_STUDIO_REQUIRE_SIGNING=false APPLE_API_KEY=
expect "require=false with a missing secret: unsigned" '[[ $status -eq 0 && $out == "sign=false" ]]'

bash "$script" bogus >/dev/null 2>&1
status=$?
out="" err=""
expect "unknown command: usage error" '[[ $status -eq 2 ]]'

bash "$script" verify "${TMPDIR:-/tmp}/does-not-exist-$$.app" >/dev/null 2>&1
status=$?
expect "verify of a missing app: fails" '[[ $status -ne 0 ]]'

if [[ $failures -gt 0 ]]; then
  echo "$failures test(s) failed"
  exit 1
fi
echo "all tests passed"
