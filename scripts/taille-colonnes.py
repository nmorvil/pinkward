# /// script
# dependencies = ["duckdb>=1.2"]
# ///
import sys, duckdb
c = duckdb.connect(sys.argv[1], read_only=True)
print(c.sql(f"""SELECT column_name, count(DISTINCT block_id) * 256 / 1024 AS mo_approx, any_value(compression) AS compression
FROM pragma_storage_info('{sys.argv[2]}') WHERE block_id >= 0 GROUP BY 1 ORDER BY 2 DESC LIMIT 12"""))
print(c.sql(f"SELECT round(avg(strlen(victimDamageReceived::VARCHAR))) AS octets_moyens, count(victimDamageReceived) AS lignes FROM {sys.argv[2]}"))
