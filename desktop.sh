#!/bin/sh
set -eu
bin=${BIN:-ortam}
vm=${1:?pass a running computer name}
shift
run() {
  exec "$bin" exec "$vm" -- env DISPLAY=:99 "$@"
}
usage() {
  echo 'expected ortam desktop NAME watch|control|install|start|screen or an xdotool action' >&2
  exit 2
}
case "${1:-}" in
  install|start|watch|control) [ "$#" = 1 ] || usage ;;
  screen) [ "$#" = 1 ] || usage; run scrot -; exit ;;
  "") usage ;;
  *) run sh -ec 'xdotool "$@" >&2; exec scrot -' sh "$@"; exit ;;
esac

password=$(run flock .ortam-desktop.lock sh -es -- "$1" <<'GUEST'
mode=$1
set -- tigervnc-standalone-server tigervnc-tools novnc websockify tmux \
  curl openbox xdotool scrot xclip xterm xfonts-base fonts-dejavu-core
if [ "$(dpkg-query -W -f='${db:Status-Status}\n' "$@" 2>/dev/null | grep -cx installed)" -ne "$#" ]; then
  echo 'Installing desktop packages. The computer needs internet access for this step.' >&2
  sudo -n apt-get update -qq
  sudo -n env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends "$@"
  sudo -n apt-get clean
fi </dev/null >&2
if [ "$mode" = install ]; then exit; fi
if ! systemctl is-active --quiet desktop; then
  sudo -n systemd-run --quiet --collect --unit=desktop --uid="$(id -u)" --working-directory="$HOME" \
    -p RuntimeDirectory=ortam-desktop -p RuntimeDirectoryMode=0700 \
    -p 'ExecStartPost=/bin/sh -ec "until curl -qfsI -o /dev/null http://127.0.0.1:6080/vnc.html; do sleep .1; done; exec xdotool search --sync --onlyvisible --class ^XTerm$ windowactivate --sync"' \
    --setenv=HOME="$HOME" --setenv=DISPLAY=:99 bash -ec '
  umask 077
  cd "$RUNTIME_DIRECTORY"
  for role in control watch; do
    LC_ALL=C tr -dc A-Za-z0-9 </dev/urandom | head -c 8 > "$role"
    test "$(wc -c < "$role")" = 8
    echo >> "$role"
  done
  if cmp -s control watch; then exit 1; fi
  cat control watch | tigervncpasswd -f > roles
  type curl xterm tmux xdotool >/dev/null
  coproc Xtigervnc :99 -displayfd 3 -geometry 1024x768 -depth 24 -nolisten tcp -noreset -rfbport -1 \
    -rfbunixpath "$PWD/view" -rfbunixmode 0600 -SecurityTypes VncAuth -PasswordFile "$PWD/roles" \
    -AlwaysShared -AcceptCutText=0 -SendCutText=0 -AcceptSetDesktopSize=0 3>&1 >&2
  read -r display <&"$COPROC"
  [[ $display = 99 ]]
  websockify --web /usr/share/novnc --unix-target "$PWD/view" 127.0.0.1:6080 &
  cd "$HOME"
  openbox --startup "xterm -title Workspace -fa \"DejaVu Sans Mono\" -fs 14 -bg \"#152333\" -fg \"#ebf2ff\" -geometry 76x24+80+48 -e tmux new-session -A -s main" &
  wait -n
' || {
    sudo -n journalctl -u desktop -n 15 >&2
    exit 1
  }
fi
if [ "$mode" != start ]; then cat "/run/ortam-desktop/$mode"; fi
GUEST
)
case "$1" in install|start) exit ;; esac
case "$password" in *[!a-zA-Z0-9]*) password='' ;; esac
if [ "${#password}" != 8 ]; then
  echo 'invalid desktop password' >&2
  exit 1
fi
export ORTAM_PREVIEW_PATH="/vnc.html#autoconnect=true&resize=scale&password=$password"
exec "$bin" preview "$vm" 6080
