#!/bin/sh
set -eu
bin=${BIN:-target/release/ortam}
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
unset ORTAM_CONTROLLER
mkdir "$d/owners"
export ORTAM_HOME="$d" ORTAM_POOL=a,b TRACE="$d/calls" PATH="$d:$PATH"
cat >"$d/ssh" <<'SSH'
#!/bin/sh
while [ "$1" != -- ]; do shift; done
printf '%s %s\n' "$2" "$3" >>"$TRACE"
case "$2" in "${DOWN:-}") exit 255;; esac
if [ "$3" = "ortam ps" ]; then
 if [ "$2" = b ]; then printf 'other\t128\t1\tbase\trunning\n'; fi
 exit 0
fi
exit "${RESULT:-0}"
SSH
chmod +x "$d/ssh"
"$bin" up dev
"$bin" fork dev --ephemeral left right
"$bin" exec left -- echo "a'b"
"$bin" stop right
test "$(grep -c "^a ortam '" "$TRACE")" = 4
if DOWN=a "$bin" up dev; then exit 1; fi
if ORTAM_POOL=b "$bin" exec dev -- true; then exit 1; fi
if "$bin" up Dev; then exit 1; fi
if "$bin" fork dev Left; then exit 1; fi
if "$bin" import test ./local.qcow2; then exit 1; fi
if "$bin" up ../escape; then exit 1; fi
if DOWN=a "$bin" ps; then exit 1; fi
RESULT=42 "$bin" exec dev -- false && exit 1 || test "$?" = 42
if RESULT=255 "$bin" up lost; then exit 1; fi
DOWN=a "$bin" exec lost -- true && exit 1 || test "$?" = 255
DOWN=a "$bin" up fresh
if "$bin" fork dev fresh; then exit 1; fi
grep -q "^b ortam 'up' 'fresh'" "$TRACE"
if RESULT=1 "$bin" template dev; then exit 1; fi
test ! -e "$d/owners/.template-dev"
"$bin" template dev
if RESULT=255 "$bin" suspend dev; then exit 1; fi
test "$(cat "$d/owners/dev")" = a
"$bin" suspend dev
test ! -e "$d/owners/dev"
ORTAM_POOL=b "$bin" up dev
test "$(cat "$d/owners/dev")" = b
"$bin" fork dev --from-template attempt
test "$(cat "$d/owners/attempt")" = a
"$bin" stop dev
test ! -e "$d/owners/dev"
if RESULT=255 "$bin" delete left; then exit 1; fi
test "$(cat "$d/owners/left")" = a
"$bin" delete left right
test ! -e "$d/owners/left"
test ! -e "$d/owners/right"
export ORTAM_POOL=$(python3 -c 'print(",".join(f"h{i}" for i in range(100)))')
: >"$TRACE"
"$bin" up one
test "$(wc -l <"$TRACE")" -eq 3
"$bin" exec one -- true
test "$(wc -l <"$TRACE")" -eq 4
for i in 1 2 3 4 5 6 7 8; do "$bin" up race & done
wait
test "$(grep -c "ortam 'up' 'race'" "$TRACE")" = 8
test "$(grep "ortam 'up' 'race'" "$TRACE" | sort -u | wc -l)" -eq 1
ORTAM_CONTROLLER=controller "$bin" exec one -- true
grep -q "^controller ortam --controller 'exec' 'one'" "$TRACE"
if (unset ORTAM_POOL; "$bin" --controller up missing); then exit 1; fi
if (unset ORTAM_HOME; "$bin" --controller up missing); then exit 1; fi
"$bin" --controller exec one -- true
if ORTAM_CONTROLLER=controller "$bin" --pool a,b up bypass; then exit 1; fi
if ORTAM_CONTROLLER=controller "$bin" --host a up one; then exit 1; fi
if ORTAM_HOME=. "$bin" up one; then exit 1; fi
if ORTAM_HOME=. "$bin" --controller up one; then exit 1; fi
mv "$d/owners" "$d/held"
if "$bin" up missing; then exit 1; fi
test ! -e "$d/owners"
echo PASS
