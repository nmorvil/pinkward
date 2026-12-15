# /// script
# dependencies = ["duckdb>=1.2"]
# ///
"""Fake history for benchmarks: copies every match/timeline lot N times under new match ids.

uv run scripts/bench-gen.py data/raw data-bench/raw 20
"""
import shutil
import sys
from pathlib import Path
import duckdb

src, dst, n = Path(sys.argv[1]), Path(sys.argv[2]), int(sys.argv[3])
shutil.rmtree(dst, ignore_errors=True)
shutil.copytree(src, dst)
c = duckdb.connect()
for kind in ("match", "timeline"):
    for f in sorted((src / f"kind={kind}").rglob("*.parquet")):
        for i in range(1, n):
            out = dst / f"kind={kind}" / f.parent.name / f"{f.stem}-c{i:02d}.parquet"
            c.execute(f"COPY (SELECT key || '_c{i}' AS key, collected_at, body FROM read_parquet('{f}')) TO '{out}' (FORMAT parquet, COMPRESSION zstd)")
print(c.execute(f"SELECT count(*) FROM read_parquet('{dst}/kind=match/**/*.parquet')").fetchone()[0], "parties")
