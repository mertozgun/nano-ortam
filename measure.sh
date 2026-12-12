set -eu
umask 077
export ORTAM_HOME=$PWD/h ORTAM_STORE=$PWD/store ORTAM_KEY_FILE=$PWD/key ORTAM_AUTOSAVE_SECS=0
openssl rand -hex 32 >key
sh image.sh
for bin in old new; do
    if [ "$bin" = old ]; then
        git show v0.9.0:src/disk.rs >src/disk.rs
    else
        git show HEAD:src/disk.rs >src/disk.rs
    fi
    cargo build --release --locked
    cp target/release/ortam "$bin"
    python3 inject.py probe.rs
    for i in 1 2 3 4 5; do
        cargo test --release --locked overlay_cost -- --nocapture
    done
done
bash prepare.sh
python3 -u paired.py
