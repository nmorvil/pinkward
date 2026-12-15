# /// script
# dependencies = ["duckdb>=1.2"]
# ///
import duckdb
c = duckdb.connect("data/pinkward.duckdb", read_only=True)
q = lambda s: c.sql(s).fetchall()
names = [r[0] for r in q("select metric from metric_catalog where metric like 'lane\\_%' escape '\\' or metric like 'eco\\_%' escape '\\' or metric in ('cs_per_min_10','gold_diff_15') order by 1")]
for n in names:
    print("==", n)
    for r in q(f"""select role, count(*) n, round(avg(value),3) mean, round(median(value),3) med,
        round(min(value),2) mn, round(max(value),2) mx from metric_values where metric='{n}' group by 1 order by 1"""):
        print("  ", r)
m = "EUW1_8073999802"
print("hand check, match", m)
print(" ka diff 15 (by participant):", q(f"select p.participant_id, value from metric_values v join stg_participants p using(match_id, puuid) where metric='lane_ka_diff_15' and match_id='{m}' order by 1"))
print(" manual K+A before 15:00 per participant:", q(f"""select pid, count(*) from (
  select killer_id pid from stg_kills where ts_ms<900000 and match_id='{m}' and killer_id>0
  union all select unnest(assist_ids) from stg_kills where ts_ms<900000 and match_id='{m}') group by 1 order by 1"""))
print(" plates by participant (metric):", q(f"select p.participant_id, value from metric_values v join stg_participants p using(match_id, puuid) where metric='lane_turret_plates' and match_id='{m}' order by 1"))
print(" plates by participant (events):", q(f"select killer_id, count(*) from stg_buildings where type='TURRET_PLATE_DESTROYED' and match_id='{m}' and killer_id>0 group by 1 order by 1"))
print(" solo kills (metric):", q(f"select p.participant_id, value from metric_values v join stg_participants p using(match_id, puuid) where metric='lane_solo_kills' and match_id='{m}' order by 1"))
print(" solo kills (events):", q(f"select killer_id, count(*) from stg_kills where match_id='{m}' and killer_id>0 and assist_count=0 group by 1 order by 1"))
print(" gold diff: old metric vs lane_minute_diff mismatches:", q("select count(*) from metric_values v join lane_minute_diff d on d.match_id=v.match_id and d.puuid=v.puuid and d.minute=15 where v.metric='gold_diff_15' and abs(v.value-d.gold_diff)>1e-9"))
print(" first_back < 90 s:", q("select count(*) filter(where value<90), count(*) from metric_values where metric='lane_first_back'"))
print(" first back p1/p5/p50 :", q("select quantile_cont(value,[.01,.05,.5]) from metric_values where metric='lane_first_back'"))
print(" first_back vs gold_diff_15 correlation by role:", q("select a.role, round(corr(a.value,b.value),3) from metric_values a join metric_values b using(match_id,puuid) where a.metric='lane_first_back' and b.metric='gold_diff_15' group by 1 order by 1"))
