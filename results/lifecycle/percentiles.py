import math
import re
from pathlib import Path

for workers in [16, 32]:
    lines = Path(f"soak{workers}.txt").read_text().splitlines()
    assert "SOAK PASS" in lines
    samples = [line.split() for line in lines if re.fullmatch(r"turn [0-9]+ [0-9]+ [0-9.]+", line)]
    assert len({(i, k) for _, i, k, _ in samples}) == len(samples)
    times = sorted(float(t) for _, _, _, t in samples)
    total = workers * 72
    missing = total - len(times)
    index = math.ceil(total * 0.95) - 1
    print(workers, missing, times[index - missing], times[index], sum(t > 1 for t in times))
