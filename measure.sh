set -eu
umask 077
export ORTAM_HOME=$PWD/h ORTAM_STORE=$PWD/store ORTAM_KEY_FILE=$PWD/key ORTAM_AUTOSAVE_SECS=0
openssl rand -hex 32 >key
mkdir h store
sh image.sh
cargo build --release --locked
cp target/release/ortam .
./ortam import base debian.qcow2
python3 -u wait.py
mkdir report
printf '%s\n' '#!/bin/sh' 'exec /usr/bin/qemu-system-x86_64 "$@" -device virtio-balloon-pci,free-page-reporting=on' > report/qemu-system-x86_64
chmod +x report/qemu-system-x86_64
ORTAM_EXPERIMENT=report python3 -u -c 'from wait import trial; trial("report",[])'
