#!/bin/bash
set -euo pipefail
umask 077
fail() { echo "$*" >&2; exit 1; }

[[ $# == 1 && $1 == s3://?* ]] || fail 'Usage: ortamd install s3://BUCKET/PREFIX'
[[ $EUID != 0 && $(uname -m) == x86_64 && -c /dev/kvm ]] || fail 'Use a regular user with sudo on an x86-64 KVM host.'
if ! grep -Fxq 'VERSION_ID="24.04"' /etc/os-release || ! grep -Fxq 'ID=ubuntu' /etc/os-release; then
  fail 'Expected Ubuntu 24.04.'
fi
[[ -z ${ORTAM_CONTROLLER:-} && -z ${AWS_SESSION_TOKEN:-} ]] || fail 'Use a server account with persistent S3 access.'
home=$HOME/.nano-ortam
cli=$HOME/.local/bin/ortam
daemon=$HOME/.local/bin/ortamd
unit=/etc/systemd/system/ortam-api.service
exec 9>"$HOME/.ortam-install.lock"
flock -n 9 || fail 'Another install is active.'
tmp=$(mktemp -d "$HOME/.install.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
if [[ -f $home/current ]]; then
  mapfile -t old < "$home/current"
  [[ ${#old[@]} == 8 ]] || fail 'Incomplete installation settings.'
  [[ ${old[2]} == "$1" ]] || fail 'This account uses a different store.'
  [[ -z ${ORTAM_RUNNER:-} || ${old[0]} == "$ORTAM_RUNNER" ]] || fail 'This account has a different role.'
  if [[ ! -v AWS_ENDPOINT_URL_S3 && ! -v AWS_REGION && ! -v AWS_ACCESS_KEY_ID && ! -v AWS_SECRET_ACCESS_KEY ]]; then
    export AWS_ENDPOINT_URL_S3=${old[4]} AWS_REGION=${old[5]} AWS_ACCESS_KEY_ID=${old[6]} AWS_SECRET_ACCESS_KEY=${old[7]}
  fi
  runner=${old[0]}
  pool=${ORTAM_POOL-${old[1]}}
  [[ -f $home/key ]] || fail 'Restore the original key before reinstalling.'
else
  runner=${ORTAM_RUNNER:-.}
  pool=${ORTAM_POOL:-}
fi
if [[ $runner == . ]]; then
  [[ -z $pool || $pool =~ ^\.(,[a-zA-Z0-9][a-zA-Z0-9_.-]*)+$ ]] || fail 'Expected a pool like .,second'
  [[ -z $(tr , '\n' <<< "$pool" | sort | uniq -d) ]] || fail 'Repeated runner alias.'
else
  [[ $runner =~ ^[a-zA-Z0-9][a-zA-Z0-9_.-]*$ && -z $pool ]] || fail 'Expected one runner alias.'
fi

unset ORTAM_POOL
export ORTAM_STORE=$1 ORTAM_HOME=$home
: "${AWS_ENDPOINT_URL_S3:?}" "${AWS_REGION:?}" "${AWS_ACCESS_KEY_ID:?}" "${AWS_SECRET_ACCESS_KEY:?}"
if [[ -e $home || -L $home ]]; then
  [[ ! -L $home && -d $home && $(stat -c %a "$home") == 700 ]] || fail 'Expected a private Ortam directory (mode 700).'
fi
if [[ ! -f $home/current && -e $HOME/.config/ortam/controller ]]; then
  fail 'Run ortam disconnect before setting up this host.'
fi
for path in "$cli" "$daemon"; do
  [[ $(command -v "${path##*/}" || echo "$path") == "$path" ]] || fail 'Use a clean account.'
done
if [[ -L $cli ]]; then
  case $(readlink "$cli") in
    ortamd) [[ -f $home/current ]] || fail 'Unrecognized server link.' ;;
    .ortam-cli) [[ -f $cli && ! -L ${cli%/*}/.ortam-cli ]] || fail 'Unrecognized client link.' ;;
    *) fail "Leaving $cli unchanged." ;;
  esac
elif [[ -e $cli ]]; then
  launcher_v024=dcca41d95c54247f6be4b6327d568e7c3fa7d0e7450fd2898a5a42eef6cd38f0
  [[ -f $home/current && -f $cli && $(sha256sum < "$cli") == "$launcher_v024  -" ]] || fail "Leaving $cli unchanged."
fi
cat > "$tmp/daemon" <<'LAUNCH'
#!/bin/bash
set -eu
export ORTAM_HOME=$HOME/.nano-ortam
if [[ ${0##*/} == ortam ]]; then
  set -- __client "$@"
elif [[ ${1:-} == install ]]; then
  exec "$(sed -n '4p' "$ORTAM_HOME/current")" "$@"
fi
export ORTAM_KEY_FILE=$ORTAM_HOME/key
[[ ! -v ORTAM_CONTROLLER ]] || { echo 'Unset ORTAM_CONTROLLER on this server.' >&2; exit 1; }
unset ORTAM_POOL AWS_SESSION_TOKEN
{
  read -r runner
  read -r pool
  IFS= read -r ORTAM_STORE
  IFS= read -r release
  IFS= read -r AWS_ENDPOINT_URL_S3
  IFS= read -r AWS_REGION
  IFS= read -r AWS_ACCESS_KEY_ID
  IFS= read -r AWS_SECRET_ACCESS_KEY
} < "$ORTAM_HOME/current"
[[ ${ORTAM_RUNNER:-.} == "$runner" ]] || { echo 'Wrong runner. Use the first server.' >&2; exit 1; }
export ORTAM_RUNNER=$runner ORTAM_STORE AWS_ENDPOINT_URL_S3 AWS_REGION AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY
if [[ -n $pool ]]; then export ORTAM_POOL=$pool; fi
exec "$release" "$@"
LAUNCH

if [[ -e $daemon || -L $daemon ]]; then
  [[ -f $home/current && -f $daemon && ! -L $daemon ]] || fail "Leaving $daemon unchanged."
  cmp -s "$tmp/daemon" "$daemon" || fail "Leaving $daemon unchanged."
fi
if [[ ! -d $home/releases ]]; then
  [[ ! -e $unit && ! -L $unit ]] || fail 'Use a clean account.'
  if [[ -e $home ]]; then
    [[ -O $home && -z $(find "$home" -mindepth 1 -print -quit) ]] || fail 'Use a clean account.'
  fi
  echo 'Installing KVM tools...'
  sudo apt-get update -qq
  sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    qemu-system-x86 qemu-utils genisoimage openssh-client curl libdigest-sha-perl util-linux openssl
  sudo usermod -aG kvm "$(id -un)"
  mkdir -p "$home/releases" "$HOME/.local/bin"
fi
sg kvm -c 'test -r /dev/kvm && test -w /dev/kvm'

if [[ -n ${ORTAM_KEY_FILE:-} ]]; then
  "$0" inspect base >/dev/null
  if [[ -f $home/current ]]; then
    cmp -s "$home/key" "$ORTAM_KEY_FILE" || fail 'Existing key differs.'
  else
    install -m 600 "$ORTAM_KEY_FILE" "$tmp/key"
    mv "$tmp/key" "$home/key"
  fi
elif [[ ! -f $home/key ]]; then
  [[ $runner == . ]] || fail 'Set ORTAM_KEY_FILE to the shared key.'
  openssl rand -hex 32 > "$tmp/key"
  mv "$tmp/key" "$home/key"
fi
export ORTAM_KEY_FILE=$home/key
echo "Back up $home/key off this server. Keep it private."
if [[ $runner == . && ! -e $unit ]] && ! "$0" inspect base >/dev/null 2>"$tmp/error"; then
  cd "$tmp"
  export ORTAM_INSTALLER=$0
  sg kvm -c "exec \"\$ORTAM_INSTALLER\" __image"
  "$0" import base debian.qcow2
fi
"$0" inspect base >/dev/null

version=$("$0" --version)
release=$home/releases/${version#ortamd }
printf '%s\n' "$runner" "$pool" "$1" "$release" "$AWS_ENDPOINT_URL_S3" "$AWS_REGION" \
  "$AWS_ACCESS_KEY_ID" "$AWS_SECRET_ACCESS_KEY" > "$tmp/settings"
[[ $(wc -l < "$tmp/settings") == 8 ]] || fail 'Invalid storage settings.'
if [[ $runner == . ]]; then
  {
    echo '[Service]'
    echo "User=$(id -un)"
    cat <<'UNIT'
ExecStart=/bin/sh -c 'exec "$$HOME/.local/bin/ortamd" serve "$$HOME/.nano-ortam/token"'
KillMode=process
Restart=on-failure
[Install]
WantedBy=multi-user.target
UNIT
  } > "$tmp/api"
  if [[ -e $unit ]] && ! cmp -s "$tmp/api" "$unit"; then
    sed 's|bin/ortamd" serve |bin/ortam" server serve |' "$tmp/api" | cmp -s - "$unit" || fail 'Existing API service differs.'
  fi
fi
if [[ -e $release ]]; then
  cmp -s "$0" "$release" || fail 'Different binary for the same release.'
fi
if ! cmp -s "$tmp/settings" "$home/current" || [[ ! -x $release || ! -x $daemon || $(readlink "$cli") != ortamd ]] ||
   { [[ $runner == . ]] && ! cmp -s "$tmp/api" "$unit"; }; then
  if [[ -e $unit ]] && systemctl is-active --quiet ortam-api; then fail 'Stop the API before changing this installation.'; fi
  if [[ -n $pool ]]; then export ORTAM_POOL=$pool; fi
  active=$("$0" ps)
  [[ -z $active ]] || fail 'Stop or suspend computers before maintenance.'
  install -m 700 "$0" "$tmp/bin"
  mv -T "$tmp/bin" "$release"
  chmod 700 "$tmp/daemon"
  ln -s ortamd "$tmp/cli"
  if [[ ! -f $home/current ]]; then mv -T "$tmp/settings" "$home/current"; fi
  mv -T "$tmp/daemon" "$daemon"
  mv -T "$tmp/cli" "$cli"
  if [[ -e $tmp/settings ]]; then mv -T "$tmp/settings" "$home/current"; fi
fi
if [[ $runner == . ]]; then
  if [[ ! -e $home/token ]]; then
    openssl rand -hex 32 > "$tmp/token"
    mv "$tmp/token" "$home/token"
  fi
  if ! cmp -s "$tmp/api" "$unit"; then
    sudo install -m 644 "$tmp/api" "$unit"
    sudo systemctl daemon-reload
  fi
  sudo systemctl enable --now ortam-api
  status=$(curl -qs --noproxy '*' --retry 4 --retry-connrefused --retry-delay 1 -o /dev/null -w '%{http_code}' \
    -H 'Content-Type: application/json' --data '{"computer":"base"}' http://127.0.0.1:7744/inspect)
  [[ $status == 401 ]] || fail 'Expected a private API.'
  systemctl is-active --quiet ortam-api || fail 'Check journalctl -u ortam-api.'
  echo "API on 127.0.0.1:7744. Token file: $home/token"
fi
echo "$version installed. Sign in again before using the CLI."
