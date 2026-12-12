from pathlib import Path
import sys
p=Path("src/disk.rs")
p.write_text(p.read_text().rstrip()[:-1]+Path(sys.argv[1]).read_text()+'}\n')
