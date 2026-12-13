#!/bin/sh
set -eu
unset ORTAM_CONTROLLER ORTAM_POOL ORTAM_RUNNER ORTAM_FLEET_STORE
bin=$(command -v "${BIN:-target/release/ortam}")
case "$bin" in /*) ;; *) bin=$PWD/$bin;; esac
image=${1:?pass a Debian genericcloud qcow2}
test -r "$image"
d=$(mktemp -d)
export ORTAM_KEY_FILE=$d/key
openssl rand -hex 32 >"$d/key"

retire() (
  export ORTAM_HOME=$d/$1 ORTAM_STORE=$d/$2 ORTAM_KEY_FILE=$d/${3:-key}
  test -d "$ORTAM_HOME" || exit 0
  rows=$("$bin" ps) || exit 1
  for vm in $(printf '%s\n' "$rows" | cut -f1); do
    "$bin" delete "$vm" || exit 1
  done
  rows=$("$bin" ps) && test -z "$rows"
)

cleanup() {
  result=$?
  unset ORTAM_CONTROLLER ORTAM_POOL ORTAM_RUNNER ORTAM_FLEET_STORE
  if ! finish; then
    echo "Cannot confirm cleanup. Kept $d" >&2
    exit 1
  fi
  if [ "$result" -ne 0 ]; then
    if [ -f "$d/trace" ]; then tail -30 "$d/trace"; fi
    find "$d" -name '*.log' -exec tail -20 {} \;
  fi
  rm -rf "$d"
}
trap cleanup EXIT
