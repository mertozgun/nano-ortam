#!/bin/sh
set -eu

fail() { echo "$*" >&2; exit 1; }

install_ortam() {
  umask 077
  case "$#:${1:-}:$(uname -sm)" in
    '2:server:Linux x86_64') asset=ortamd-linux-x86_64 ;;
    '0::Darwin arm64') asset=ortam-macos-arm64 ;;
    '0::Linux x86_64') asset=ortam-linux-x86_64 ;;
    *) fail 'Use no arguments for the CLI, or server s3://BUCKET/PREFIX on Ubuntu x86-64.' ;;
  esac
  bin=${HOME:?}/.local/bin
  if [ "$#" = 0 ] && { [ -e "$HOME/.nano-ortam/current" ] || [ -d "$HOME/.nano-ortam/releases" ]; }; then
    fail "This is an Ortam server. See https://ortam.dev/docs/deploy/#upgrade-or-change-the-pool"
  fi
  mkdir -p "$bin"
  tmp=$(mktemp -d "$bin/.install.XXXXXXXX")
  trap 'rm -rf "$tmp"' EXIT
  start=$PWD
  cd "$tmp"
  url=https://github.com/mertozgun/nano-ortam/releases/latest/download
  curl -qfsSL --proto '=https' "$url/$asset" > "$asset"
  curl -qfsSL --proto '=https' "$url/SHA256SUMS" > SHA256SUMS
  grep -E "^[a-f0-9]{64}  $asset$" SHA256SUMS > checksum || fail "No checksum for $asset."
  case $asset in
    ortam-macos-arm64) shasum -a 256 -c checksum ;;
    *) sha256sum -c checksum ;;
  esac
  chmod 700 "$asset"
  if [ "$#" = 2 ]; then
    cd "$start"
    "$tmp/$asset" install "$2"
    return
  fi
  version=$("./$asset" --version)

  cli=$bin/ortam
  target=$bin/.ortam-cli
  if [ -d "$target" ] || [ -L "$target" ]; then fail "Expected a regular file at $target."; fi
  if [ "$(readlink "$cli" || :)" = .ortam-cli ]; then
    mv -f "$asset" "$target"
  else
    if [ -e "$cli" ] || [ -L "$cli" ]; then fail "Leaving your existing $cli unchanged."; fi
    if [ -e "$target" ]; then
      if [ ! -f "$target" ] || [ ! -x "$target" ] || ! cmp -s "$asset" "$target"; then
        fail "Move $target aside before installing Ortam."
      fi
    else
      ln "$asset" "$target"
    fi
    ln -s .ortam-cli "$cli"
  fi
  echo "$version installed at $bin/ortam"
  if [ "$(command -v ortam || :)" != "$bin/ortam" ]; then
    echo "export PATH=\"\$HOME/.local/bin:\$PATH\""
  fi
  echo 'On your laptop, replace box with your SSH alias and run'
  echo '  ortam connect box'
  echo '  ortam ls'
}

install_ortam "$@"
