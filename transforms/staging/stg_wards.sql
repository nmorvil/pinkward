-- One row per real ward placed ('placed', by its creator) or destroyed ('killed', by its killer). Riot gives no ward
-- position.
-- Real wards only: SIGHT_WARD, YELLOW_TRINKET, BLUE_TRINKET, CONTROL_WARD. Left out, more than half of the events:
-- ward_type UNDEFINED (the units of champions such as Zyra plants, Nidalee traps, Bard chimes, Jhin traps, Yorick,
-- Shen or Zoe) and TEEMO_MUSHROOM.
-- unique_key: match_key
-- Written as a table, not a view: read by a metric (vis_blue_trinket_time), which cannot read a view built on the raw events.
SELECT
    match_key, ts_s, phase,
    CASE type WHEN 'WARD_PLACED' THEN 'placed' ELSE 'killed' END AS action,
    ward_type, actor_player_id AS player_id
FROM stg_events
WHERE type IN ('WARD_PLACED', 'WARD_KILL') AND actor_player_id IS NOT NULL
  AND ward_type IN ('SIGHT_WARD', 'YELLOW_TRINKET', 'BLUE_TRINKET', 'CONTROL_WARD')
