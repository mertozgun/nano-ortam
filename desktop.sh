#!/bin/sh
set -eu
bin=${BIN:-ortam}
vm=${1:?pass a running computer name}
shift
run() {
  "$bin" exec "$vm" -- env DISPLAY=:99 "$@"
}
case "${1:-}" in
  install)
    run sudo apt-get update -qq
    run sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      tigervnc-standalone-server tigervnc-tools novnc websockify tmux \
      curl openbox xdotool scrot xclip xterm xfonts-base fonts-dejavu-core
    run sudo apt-get clean
    ;;
  start)
    run sh -es <<'GUEST'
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
GUEST
    ;;
  watch|control)
    password=$(run cat "/run/ortam-desktop/$1")
    case "$password" in *[!a-zA-Z0-9]*) exit 1 ;; esac
    test "${#password}" = 8
    export ORTAM_PREVIEW_PATH="/vnc.html#autoconnect=true&resize=scale&password=$password"
    exec "$bin" preview "$vm" 6080
    ;;
  screen) run scrot - ;;
  "") echo 'expected install, start, watch, control, screen or an xdotool action' >&2; exit 2 ;;
  *) run sh -ec 'xdotool "$@" >&2; exec scrot -' sh "$@" ;;
esac
