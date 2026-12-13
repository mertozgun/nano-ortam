import os,json,pathlib,re
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
P=pathlib.Path
def analyze():
    root=P(os.environ['ORTAM_STORE'])
    box=AESGCM(bytes.fromhex(P(os.environ['ORTAM_KEY_FILE']).read_text()))
    roots=list((root/'saves').glob('*'))+[sorted(d.glob('[0-9]*'))[0] for d in root.glob('env-*')]
    reachable=set()
    logical=0
    for p in roots:
        data=p.read_bytes()
        raw=box.decrypt(data[:12],data[12:],p.relative_to(root).as_posix().encode())
        json.loads(raw)
        for key in re.findall(rb'"([0-9a-f]{64}|pages/[0-9a-f]{32})"',raw):
            k=key.decode()
            item=root/(k if k.startswith('pages/') else 'blocks/'+k)
            logical+=item.stat().st_size
            reachable.add(item)
    physical=sum(p.stat().st_size for p in reachable)
    print('reachable',len(reachable),physical,'logical',logical,'dedup',logical-physical)
