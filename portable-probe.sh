set -eu
umask 077
export ORTAM_HOME=$PWD/h ORTAM_STORE=$PWD/store ORTAM_KEY_FILE=$PWD/key ORTAM_AUTOSAVE_SECS=0
openssl rand -hex 32 >key
mkdir h store
sh image.sh
cargo build --release --locked
cp target/release/ortam .
./ortam import base debian.qcow2
./ortam up dev --memory 768 --internet --cpus 1
./ortam exec dev -- sh -ec 'test -d /sys/bus/virtio/drivers/virtio_balloon/virtio*; cat /proc/sys/kernel/random/boot_id >boot'
./ortam suspend dev portable --portable
./ortam resume dev portable
./ortam exec dev -- python3 -c 'data=bytearray(192*1024**2); del data'
sleep 12
./ortam exec dev -- cmp boot /proc/sys/kernel/random/boot_id
wc -l h/dev.log
tail -10 h/dev.log
./ortam stop dev
echo PASS
