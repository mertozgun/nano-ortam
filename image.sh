#!/bin/sh
set -eu
build=20261209-2687
case $(uname -m) in
  x86_64) arch=amd64; hash=5edd7292735159fc16780bd3a4316e35a3efd1cfd0bf4f8696ebb59142c764d793a4b274bbae704c7cf63b8de8dc8bff03ac8ec2c4f6e1d5e7bd0d13607afb9b ;;
  arm64|aarch64) arch=arm64; hash=ecb250c842fa90a6053f0c7c6967e114337b49cd293d5cca2bf2ae2944de706b18d7f2f32f7b8ed54fb73357c14609c8dea4314f5a0c79b5cf6835bcf72a4911 ;;
  *) echo "Unsupported CPU" >&2; exit 1 ;;
esac
verify() {
  printf '%s  %s\n' "$hash" "$1" | shasum -a 512 -c -
}
if [ -e debian.qcow2 ]; then
  verify debian.qcow2
  exit
fi
tmp=$(mktemp .debian.XXXXXXXX)
trap 'rm "$tmp"' EXIT
curl -fL --retry 2 -o "$tmp" "https://cloud.debian.org/images/cloud/trixie/$build/debian-13-genericcloud-$arch-$build.qcow2"
verify "$tmp"
chmod 400 "$tmp"
ln "$tmp" debian.qcow2
