set -eu
umask 077
export ORTAM_HOME=$PWD/h ORTAM_STORE=$PWD/store ORTAM_KEY_FILE=$PWD/key ORTAM_AUTOSAVE_SECS=0
openssl rand -hex 32 >key
mkdir h store
sh image.sh
cargo build --release --locked
cp target/release/ortam .
./ortam import base debian.qcow2
cp ortam bin-base
echo 'rustix = {version = "1.1.6", features = ["event"]}' >> Cargo.toml
python3 - <<'PY'
from pathlib import Path
src=Path('src/session.rs')
old='sleep(Duration::from_millis(25));'
assert src.read_text().count(old)==1
src.write_text(src.read_text().replace(old,"""
            use rustix::event::{poll, PollFd, PollFlags, Timespec};
            let mut fds = [PollFd::new(&listener, PollFlags::IN)];
            let _ = poll(&mut fds, Some(&Timespec { tv_sec: 1, tv_nsec: 0 }));
"""))
PY
cargo build --offline --release
cp target/release/ortam bin-event
python3 -u pause.py
