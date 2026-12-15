# /// script
# dependencies = ["duckdb>=1.2"]
# ///
import duckdb
c = duckdb.connect()
E = "read_parquet('data/riot/riot_events/**/*.parquet', union_by_name=true)"
F = "read_parquet('data/riot/riot_frames/**/*.parquet', union_by_name=true)"
q = lambda s: print(c.execute(s).fetchall())
q(f"SELECT wardType, count(*) FROM {E} WHERE type='WARD_PLACED' GROUP BY 1 ORDER BY 2 DESC")
q(f"SELECT monsterType, count(*), count(assistingParticipantIds), count(position_x) FROM {E} WHERE type='ELITE_MONSTER_KILL' GROUP BY 1")
q(f"SELECT count(*), count(position_x), count(assistingParticipantIds) FROM {E} WHERE type='CHAMPION_KILL'")
q(f"SELECT count(*), count(position_x) FROM {E} WHERE type='WARD_PLACED'")
q(f"SELECT killType, count(*) FROM {E} WHERE type='CHAMPION_SPECIAL_KILL' GROUP BY 1")
q(f"SELECT minute, min(timestamp), max(timestamp) FROM {E} WHERE minute IN (10,15) GROUP BY 1")
