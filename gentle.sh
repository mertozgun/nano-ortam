set -eu
cat /proc/swaps
uname -r
cp pressure.py gentle.py
python3 - <<'PY'
from pathlib import Path
src=Path('gentle.py')
s=src.read_text().replace("for x in ['max','384M','192M','128M','max']:","""sp.run(['sudo','tee',str(c/'memory.swap.max')],input=b'0',check=True)
    time.sleep(8)
    os.sync()
    for x in ['initial','256M','256M','256M','128M','rest']:""").replace('        limit(x)',"""        if x not in ('initial','rest'):
            sp.run(['sudo','tee',str(c/'memory.reclaim')],input=x.encode(),timeout=12,check=True)
        print('swapped bytes',(c/'memory.swap.current').read_text().strip())""")
src.write_text(s)
PY
python3 -u gentle.py
