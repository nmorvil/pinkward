# /// script
# dependencies = ["duckdb>=1.2"]
# ///
import duckdb
c = duckdb.connect()
P = "read_parquet('data/riot/riot_participants/**/*.parquet', union_by_name=true)"
cols = ["laningPhaseGoldExpAdvantage","earlyLaningPhaseGoldExpAdvantage","maxCsAdvantageOnLaneOpponent","maxLevelLeadLaneOpponent","visionScoreAdvantageLaneOpponent","laneMinionsFirst10Minutes","jungleCsBefore10Minutes","soloKills","quickSoloKills","skillshotsHit","skillshotsDodged","controlWardTimeCoverageInRiverOrEnemyHalf","takedownsFirstXMinutes","killsOnOtherLanesEarlyJungleAsLaner","killsOnLanersEarlyJungleAsJungler","enemyJungleMonsterKills","moreEnemyJungleThanOpponent","effectiveHealAndShielding","enemyChampionImmobilizations","unseenRecalls","turretPlatesTaken","epicMonsterKillsWithin30SecondsOfSpawn","pickKillWithAlly","outnumberedKills","dodgeSkillShotsSmallWindow","landSkillShotsEarlyGame"]
for col in cols:
    r = c.execute(f"SELECT round(avg(challenges_{col}),3), min(challenges_{col}), max(challenges_{col}), round(100.0*count(challenges_{col})/count(*),1), count(DISTINCT challenges_{col}) FROM {P}").fetchone()
    print(f"{col:45} avg={r[0]} min={r[1]} max={r[2]} present={r[3]}% distinct={r[4]}")
