#!/bin/sh
set -eu
bin=${BIN:-ortam}
vm=${1:?pass a running VM name}
shift
run() {
  "$bin" exec "$vm" -- env DISPLAY=:99 "$@"
}
case "${1:-}" in
  install)
    run sudo apt-get update -qq
    run sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends xvfb openbox xdotool scrot xclip xterm xfonts-base fonts-dejavu-core
    run sudo apt-get clean
    ;;
  start)
    run sh -es <<'GUEST'
sudo -n systemd-run --quiet --collect --unit=desktop --uid="$(id -u)" --working-directory="$HOME" --setenv=HOME="$HOME" --setenv=DISPLAY=:99 sh -ec '
  Xvfb :99 -screen 0 1024x768x24 -nolisten tcp -noreset &
  timeout 10 sh -c "until xdotool getdisplaygeometry 2>/dev/null; do sleep .05; done"
  xterm -title Workspace -fa "DejaVu Sans Mono" -fs 14 -bg "#152333" -fg "#ebf2ff" -geometry 76x24+32+40 &
  exec openbox
'
for i in $(seq 1 100); do
  if xdotool search --onlyvisible --class '^XTerm$' windowactivate >/dev/null 2>&1; then exit 0; fi
  sleep .1
done
sudo -n journalctl -u desktop -n 15 >&2
exit 1
GUEST
    ;;
  screen) run scrot - ;;
  "") echo 'expected install, start, screen or an xdotool action' >&2; exit 2 ;;
  *) run sh -ec 'xdotool "$@" >&2; exec scrot -' sh "$@" ;;
esac
