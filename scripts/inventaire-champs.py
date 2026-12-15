# /// script
# dependencies = ["duckdb>=1.2"]
# ///
import sys, duckdb
raw = sys.argv[1]
c = duckdb.connect(config={"memory_limit": "6GB", "threads": 4})
M = f"read_parquet('{raw}/kind=match/**/*.parquet')"
T = f"read_parquet('{raw}/kind=timeline/**/*.parquet')"
def keys(label, sql):
    rows = c.execute(sql).fetchall()
    print(f"\n## {label} ({len(rows)})"); print(" ".join(f"{k}:{t}" for k, t in rows))
# keys("match.info (scalaires et objets)", f"""SELECT k, any_value(json_type(j->k)) FROM (SELECT body::JSON->'info' AS j FROM {M} LIMIT 200), unnest(json_keys(j)) AS u(k) GROUP BY k ORDER BY k""")
# keys("participant", f"""SELECT k, any_value(json_type(p->k)) FROM (SELECT unnest(from_json(body::JSON->'$.info.participants', '["JSON"]')) AS p FROM {M} LIMIT 300), unnest(json_keys(p)) AS u(k) GROUP BY k ORDER BY k""")
# keys("participant.challenges", f"""SELECT k, any_value(json_type(p->'challenges'->k)) FROM (SELECT unnest(from_json(body::JSON->'$.info.participants', '["JSON"]')) AS p FROM {M} LIMIT 300), unnest(json_keys(p->'challenges')) AS u(k) GROUP BY k ORDER BY k""")
# keys("team", f"""SELECT k, any_value(json_type(t->k)) FROM (SELECT unnest(from_json(body::JSON->'$.info.teams', '["JSON"]')) AS t FROM {M} LIMIT 100), unnest(json_keys(t)) AS u(k) GROUP BY k ORDER BY k""")
keys("participantFrame", f"""SELECT k, any_value(json_type(pf->k)) FROM (SELECT f->'participantFrames'->'1' AS pf FROM (SELECT unnest(from_json(body::JSON->'$.info.frames', '["JSON"]')) AS f FROM {T} LIMIT 20)), unnest(json_keys(pf)) AS u(k) GROUP BY k ORDER BY k""")
keys("participantFrame.championStats", f"""SELECT k, any_value(json_type(pf->'championStats'->k)) FROM (SELECT f->'participantFrames'->'1' AS pf FROM (SELECT unnest(from_json(body::JSON->'$.info.frames', '["JSON"]')) AS f FROM {T} LIMIT 20)), unnest(json_keys(pf->'championStats')) AS u(k) GROUP BY k ORDER BY k""")
keys("participantFrame.damageStats", f"""SELECT k, any_value(json_type(pf->'damageStats'->k)) FROM (SELECT f->'participantFrames'->'1' AS pf FROM (SELECT unnest(from_json(body::JSON->'$.info.frames', '["JSON"]')) AS f FROM {T} LIMIT 20)), unnest(json_keys(pf->'damageStats')) AS u(k) GROUP BY k ORDER BY k""")
ev = f"""(SELECT unnest(from_json(f->'events', '["JSON"]')) AS e FROM (SELECT unnest(from_json(body::JSON->'$.info.frames', '["JSON"]')) AS f FROM (SELECT body FROM {T} LIMIT 150)))"""
keys("event types", f"SELECT e->>'type', count(*)::VARCHAR FROM {ev} GROUP BY 1 ORDER BY 2 DESC")
keys("event fields (tous types)", f"SELECT k, string_agg(DISTINCT json_type(e->k), '|') FROM {ev}, unnest(json_keys(e)) AS u(k) GROUP BY k ORDER BY k")
