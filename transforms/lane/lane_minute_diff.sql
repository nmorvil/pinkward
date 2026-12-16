-- Same rows as the per-minute model, with the difference to the lane opponent: cs_diff, xp_diff, gold_diff, ka_diff.
-- A lane is compared as the average of its members (one player for top, mid and jungle, two for the bot duo).
-- materialized: view
-- One grouping instead of two self-joins: the opponent's sum is the lane's sum minus the team's own.
WITH w AS (
    SELECT *,
        count(*) OVER lane - count(*) OVER team AS opp_n,
        avg(cs) OVER team AS my_cs, avg(xp) OVER team AS my_xp, avg(gold) OVER team AS my_gold, avg(ka) OVER team AS my_ka,
        (sum(cs) OVER lane - sum(cs) OVER team) / opp_n AS opp_cs,
        (sum(xp) OVER lane - sum(xp) OVER team) / opp_n AS opp_xp,
        (sum(gold) OVER lane - sum(gold) OVER team) / opp_n AS opp_gold,
        (sum(ka) OVER lane - sum(ka) OVER team) / opp_n AS opp_ka
    FROM lane_minute
    WINDOW lane AS (PARTITION BY match_key, minute, lane_key),
           team AS (PARTITION BY match_key, minute, lane_key, team_id)
)
SELECT match_key, minute, player_id, role, cs, xp, gold, ka,
    my_cs - opp_cs AS cs_diff,
    my_xp - opp_xp AS xp_diff,
    my_gold - opp_gold AS gold_diff,
    my_ka - opp_ka AS ka_diff
FROM w
WHERE opp_n > 0
