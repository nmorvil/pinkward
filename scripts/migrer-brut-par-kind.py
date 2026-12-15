# /// script
# dependencies = ["duckdb>=1.2"]
# ///
"""One-off: raw/<date>/lot-*.parquet (kind column) -> raw/kind=<kind>/date=<date>/lot-*.parquet."""
import sys
from pathlib import Path
import duckdb

raw = Path(sys.argv[1] if len(sys.argv) > 1 else "data/raw")
old = sorted(p for p in raw.glob("*/lot-*.parquet") if not p.parent.name.startswith("kind="))
c = duckdb.connect()
for f in old:
    day = f.parent.name
    for (kind,) in c.execute(f"SELECT DISTINCT kind FROM read_parquet('{f}')").fetchall():
        out = raw / f"kind={kind}" / f"date={day}" / f.name
        out.parent.mkdir(parents=True, exist_ok=True)
        c.execute(f"COPY (SELECT key, collected_at, body FROM read_parquet('{f}') WHERE kind = '{kind}') TO '{out}' (FORMAT parquet, COMPRESSION zstd)")
    f.unlink()
for d in raw.iterdir():
    if d.is_dir() and not d.name.startswith("kind=") and not any(d.iterdir()):
        d.rmdir()
print(f"{len(old)} lots migrés")
