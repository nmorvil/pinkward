# /// script
# dependencies = ["duckdb>=1.2"]
# ///
import os, sys, shutil, duckdb
from pathlib import Path
db = sys.argv[1]
out = Path.home() / "tmp" / "taille-tables"; shutil.rmtree(out, ignore_errors=True); out.mkdir(parents=True)
c = duckdb.connect(db, read_only=True)
print(c.sql("SELECT database_size, block_size, total_blocks, used_blocks, free_blocks FROM pragma_database_size()"))
mo = 1024 * 1024
for (t,) in c.execute("SELECT table_name FROM information_schema.tables WHERE table_name LIKE 'riot_%' OR table_name LIKE 'stg_%' ORDER BY 1").fetchall():
    blocks = c.execute(f"SELECT count(DISTINCT block_id) FROM pragma_storage_info('{t}') WHERE block_id >= 0").fetchone()[0]
    c.execute(f"COPY {t} TO '{out}/{t}.parquet' (FORMAT parquet, COMPRESSION zstd)")
    print(f"{t:20s} DuckDB ~{blocks * 256 / 1024:6.1f} Mo   Parquet zstd {os.path.getsize(out / f'{t}.parquet') / mo:6.1f} Mo")
shutil.rmtree(out)
