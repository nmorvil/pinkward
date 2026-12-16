-- Gold lead of each team over the other, at the exact minutes of the frames.
-- lead_at is the lead at minute `lead_minute` (NULL if the game was shorter); max_lead / min_lead are the extremes over every minute.
-- unique_key: match_key
WITH team_gold AS (
    SELECT match_key, minute, team_id, sum(total_gold) AS gold
    FROM stg_frames
    GROUP BY ALL
),
lead AS (
    SELECT a.match_key, a.team_id, a.minute, a.gold - b.gold AS lead
    FROM team_gold a
    JOIN team_gold b ON b.match_key = a.match_key AND b.minute = a.minute AND b.team_id <> a.team_id
)
SELECT
    match_key, team_id,
    max(lead) FILTER (minute = getvariable('lead_minute')) AS lead_at,
    max(lead) AS max_lead,
    min(lead) AS min_lead
FROM lead
GROUP BY ALL
