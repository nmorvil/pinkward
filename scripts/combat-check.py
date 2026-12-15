# /// script
# dependencies = ["duckdb>=1.2"]
# ///
import duckdb
c = duckdb.connect("data/pinkward.duckdb", read_only=True)
c.sql("SET threads=4")
print(c.sql("""SELECT type, count(*) n, round(avg(kills),2) kills, round(avg(players),2) players,
  count(*) FILTER (winner_team IS NULL) ties FROM fights GROUP BY ALL ORDER BY n DESC"""))
print(c.sql("SELECT count(DISTINCT match_id) matches, count(*) fights FROM fights"))
print(c.sql("""SELECT metric, count(*) n, count(DISTINCT match_id) m, round(min(value),3) mn, round(max(value),3) mx FROM metric_values
  WHERE metric LIKE 'fight\\_%' ESCAPE '\\' OR metric LIKE 'surv\\_%' ESCAPE '\\' GROUP BY metric ORDER BY metric""").show(max_rows=60, max_width=200))
for role in ['TOP','JUNGLE','MIDDLE','BOTTOM','UTILITY']:
    pass
print(c.sql("""PIVOT (SELECT metric, role, avg(value) v FROM metric_values
  WHERE (metric LIKE 'fight\\_%' ESCAPE '\\' OR metric LIKE 'surv\\_%' ESCAPE '\\' OR metric='kill_participation') AND role IS NOT NULL GROUP BY ALL)
  ON role USING round(first(v),3) GROUP BY metric ORDER BY metric""").show(max_rows=60, max_width=200))
print(c.sql("""PIVOT (SELECT metric, role, median(value) v FROM metric_values
  WHERE (metric LIKE 'fight\\_%' ESCAPE '\\' OR metric LIKE 'surv\\_%' ESCAPE '\\') AND role IS NOT NULL GROUP BY ALL)
  ON role USING round(first(v),3) GROUP BY metric ORDER BY metric""").show(max_rows=60, max_width=200))
print(c.sql("""SELECT phase, count(*) n, round(avg((kills+assists)/nullif(team_kills,0)),3) kp, max(kills+assists) maxinv, max(team_kills) maxteam FROM fight_player_phase GROUP BY ALL"""))
print(c.sql("""SELECT match_id, phase, team_id, sum(kills) k, any_value(team_kills) tk FROM fight_player_phase GROUP BY ALL HAVING sum(kills) > any_value(team_kills)*1 LIMIT 5"""))
# manual check on one match
mid = c.sql("SELECT match_id FROM fight_kills GROUP BY 1 ORDER BY count(*), 1 LIMIT 1 OFFSET 700").fetchall()[0][0]
print(mid)
print(c.sql(f"SELECT event_id, ts_s, phase, killer_id, victim_id, assist_ids, killer_team_id, shutdown_bounty, round(x) x, round(y) y, fight_id FROM fight_kills WHERE match_id='{mid}' ORDER BY event_id").show(max_rows=80, max_width=250))
print(c.sql(f"SELECT * FROM fights WHERE match_id='{mid}' ORDER BY fight_id").show(max_rows=60, max_width=250))
print(c.sql(f"SELECT event_id, ts_s, phase, shutdown_bounty, solo, under_own_tower, jungler_involved, puuid FROM surv_death_events WHERE match_id='{mid}' ORDER BY event_id").show(max_rows=80, max_width=250))
print(c.sql(f"SELECT participant_id, team_id, role, kills, deaths, assists FROM stg_participants WHERE match_id='{mid}'").show(max_width=250))
