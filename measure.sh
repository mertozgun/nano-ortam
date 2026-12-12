set -eu
umask 077
export ORTAM_HOME=$PWD/h ORTAM_STORE=$PWD/store ORTAM_KEY_FILE=$PWD/key ORTAM_AUTOSAVE_SECS=0
openssl rand -hex 32 >key
mkdir h store
sh image.sh
cargo build --release --locked
cp target/release/ortam .
./ortam import base debian.qcow2
python3 -u pressure.py
