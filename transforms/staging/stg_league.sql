-- Latest ranked solo entry per player.
SELECT pw_player_id(puuid) AS player_id, puuid, tier, rank, leaguePoints AS league_points, wins, losses, collected_at
FROM riot_league
WHERE queueType = 'RANKED_SOLO_5x5'
QUALIFY row_number() OVER (PARTITION BY puuid ORDER BY collected_at DESC) = 1
