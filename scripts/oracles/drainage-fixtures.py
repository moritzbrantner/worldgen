"""Generate spill-elevation evidence with the independently built fill-dem executable."""
import json
from pathlib import Path
import random
import subprocess
import sys

root = Path(__file__).resolve().parents[2]
cases = []
for seed in range(16):
    rng = random.Random(seed)
    columns, rows = rng.randint(5, 9), rng.randint(5, 9)
    heights = [rng.randrange(-3, 5) for _ in range(columns * rows)]
    data = " ".join(map(str, [columns, rows, *heights]))
    output = subprocess.check_output([sys.argv[1]], input=data, text=True)
    spill = list(map(int, output.split()))
    if len(spill) != len(heights):
        raise ValueError(f"incomplete reference grid for seed {seed}")
    cases.append(dict(seed=seed, columns=columns, rows=rows, heights=heights, spill=spill))
path = root / "crates/worldgen-core/fixtures/d8-spill.json"
path.write_text(json.dumps(cases, separators=(",", ":"))+"\n")
