# /// script
# dependencies = ["duckdb>=1.2"]
# ///
import duckdb
c = duckdb.connect("data/pinkward.duckdb", read_only=True)
print(c.sql("select * from wp_model order by feature"))
print(c.sql("select * from wp_model_quality"))
print(c.sql("""select metric, role, count(*) n, round(avg(value),3) mean, round(median(value),3) med, round(min(value),2) mn, round(max(value),2) mx
 from metric_values where metric like 'wp_%' group by all order by 1, 2"""))
print(c.sql("""with w as (select match_id, puuid, value from metric_values where metric='wp_wpa_per_min'),
 k as (select p.match_id, p.puuid, (p.kills+p.assists)/greatest(p.deaths,1.0) kda, (p.kills+p.assists)/nullif(sum(p.kills) over (partition by p.match_id,p.team_id),0) kp, p.kills/(p.duration_s/60.0) kpm, p.deaths/(p.duration_s/60.0) dpm from stg_participants p)
 select round(corr(w.value,kda),3) kda, round(corr(w.value,kp),3) kp, round(corr(w.value,kpm),3) kills_pm, round(corr(w.value,dpm),3) deaths_pm, round(corr(w.value, kp)*corr(w.value,kp),3) r2kp from w join k using (match_id,puuid)"""))
print(c.sql("""with w as (select match_id, puuid, value from metric_values where metric='wp_wpa_per_min'),
 k as (select p.match_id, p.puuid, p.kills,p.deaths,p.assists, (p.kills+p.assists)/greatest(p.deaths,1.0) kda, (p.kills+p.assists)/nullif(sum(p.kills) over (partition by p.match_id,p.team_id),0) kp from stg_participants p)
 select round(regr_r2(w.value, kda),3) r2_kda, round(regr_r2(w.value,kp),3) r2_kp from w join k using (match_id,puuid)"""))
print(c.sql("select kind, count(*), round(avg(abs(wpa))*100,2) mean_abs_pts, round(max(wpa)*100,1) mx, round(min(wpa)*100,1) mn from wp_events group by 1 order by 2 desc"))
print(c.sql("select round(minutes/5)*5 m, round(avg(wpa)*100,2) kill_pts from wp_events where kind='kill' and minutes<45 group by 1 order by 1"))
print(c.sql("select round(wp_before,1) wp, round(avg(wpa)*100,2) pts from wp_events where kind='kill' group by 1 order by 1"))
# calibration on holdout-ish
print(c.sql("select round(wp_after*10)/10 b, count(*), round(avg(win::int),3) from (select e.wp_after, (s.win) win from wp_events e join wp_states s on s.match_id=e.match_id and s.event_id=e.event_id and s.state='after' where e.team=100 and hash(e.match_id)%5=0) group by 1 order by 1"))
m = c.sql("select match_id from wp_events where kind='baron' limit 1").limit(1).fetchall()[0][0]
print(m)
print(c.sql(f"select event_id, round(minutes,2) min, kind, team, round(wp_before,3) b, round(wp_after,3) a, round(wpa*100,1) pts, actor_id, victim_id, assist_ids from wp_events where match_id='{m}' and kind<>'plate' order by ts_ms, event_id limit 40"))
