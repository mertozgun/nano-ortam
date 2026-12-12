set -eu
umask 077
export ORTAM_HOME=$PWD/h ORTAM_STORE=$PWD/store ORTAM_KEY_FILE=$PWD/key ORTAM_AUTOSAVE_SECS=0
openssl rand -hex 32 >key
mkdir h store
sh image.sh
cargo build --release --locked
cp target/release/ortam .
./ortam import base debian.qcow2
cp ortam bin-shared
sed -i 's/let mapping = if live.ephemeral/let mapping = if false/;s/if accel == "kvm" \&\& (internet || (live.ephemeral \&\& !branch))/if accel == "kvm"/' src/main.rs
sed -i 's/if private {/if false {/;s/reflink=never/reflink=auto/' src/session.rs
cargo build --release --locked
cp target/release/ortam bin-copy
python3 -u pause.py
