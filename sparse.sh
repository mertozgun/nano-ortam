set -eu
cp ortam original
python3 - <<'PY'
from pathlib import Path
src=Path('src/session.rs')
old='fs::copy(from.join(file), to.join(file))?;'
assert src.read_text().count(old)==1
src.write_text(src.read_text().replace(old,"""
            if file == "memory" {
                ensure!(Command::new("cp").args(["--sparse=always","--reflink=never"]).arg(from.join(file)).arg(to.join(file)).status()?.success(),"copy failed");
            } else {
                fs::copy(from.join(file), to.join(file))?;
            }
"""))
p=Path('mapped.py')
s=p.read_text().replace("    assert not o('ps')","""    assert not o('ps')
    print('suspended backed MiB',Path('h',name+'save.sleep','memory').stat().st_blocks/2048)""")
s=s[:s.index('for name in [')] + """
for name in ['normal','sparse','sparseagain','normalagain']:
    run('cp','sparsebin' if name.startswith('sparse') else 'original','candidate')
    os.replace('candidate','ortam')
    task(name,True)
"""
Path('sparse.py').write_text(s)
PY
cargo build --offline --release --locked
cp target/release/ortam sparsebin
python3 -u sparse.py
