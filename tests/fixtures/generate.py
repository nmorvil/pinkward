"""Regenerates the fake Riot payloads used by the transform integration test."""
import json

ROLES = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"]
CHAMPS = ["Ornn", "Viego", "Ahri", "Jinx", "Lulu", "Gnar", "Lee Sin", "Syndra", "Kaisa", "Nautilus"]


def puuid(pid):
    return f"puuid-{pid}"


def match(mid, start_ms, duration, bonus_mult, win_team=100):
    parts = []
    for pid in range(1, 11):
        team = 100 if pid <= 5 else 200
        parts.append({
            "participantId": pid,
            "puuid": puuid(pid),
            "riotIdGameName": f"Player{pid}",
            "riotIdTagline": "EUW",
            "teamId": team,
            "teamPosition": ROLES[(pid - 1) % 5],
            "championId": 100 + pid,
            "championName": CHAMPS[pid - 1],
            "win": team == win_team,
            "kills": pid,
            "deaths": 2,
            "assists": 2,
            "totalMinionsKilled": 150 + pid,
            "neutralMinionsKilled": 10,
            "goldEarned": 9000 + pid * 100,
            "totalDamageDealtToChampions": 15000 + pid * 500,
            "visionScore": 20 + pid,
        })
    return {
        "metadata": {"matchId": mid, "participants": [puuid(p) for p in range(1, 11)]},
        "info": {
            "gameStartTimestamp": start_ms,
            "gameDuration": duration,
            "gameVersion": "14.24.612.5432",
            "queueId": 420,
            "participants": parts,
        },
    }


def timeline(mid, bonus_mult):
    frames = []
    for m in range(16):
        pf = {}
        for pid in range(1, 11):
            pf[str(pid)] = {
                "participantId": pid,
                "totalGold": 500 + 300 * m + pid * bonus_mult * m,
                "xp": 200 * m,
                "level": 1 + m // 2,
                "minionsKilled": 6 * m,
                "jungleMinionsKilled": 2 * m,
                "damageStats": {"totalDamageDoneToChampions": 100 * m * pid},
            }
        frames.append({"timestamp": m * 60000, "participantFrames": pf, "events": []})
    return {
        "metadata": {"matchId": mid, "participants": [puuid(p) for p in range(1, 11)]},
        "info": {"frameInterval": 60000, "frames": frames},
    }


def league(pid, lp):
    return [
        {"queueType": "RANKED_FLEX_SR", "tier": "GOLD", "rank": "II", "puuid": puuid(pid), "leaguePoints": 10, "wins": 3, "losses": 3},
        {"queueType": "RANKED_SOLO_5x5", "tier": "CHALLENGER", "rank": "I", "puuid": puuid(pid), "leaguePoints": lp, "wins": 200, "losses": 150},
    ]


def dump(name, obj):
    with open(name, "w") as f:
        json.dump(obj, f, indent=1)


dump("match-EUW1_1.json", match("EUW1_1", 1765000000000, 1800, 10))
dump("match-EUW1_2.json", match("EUW1_2", 1765100000000, 1500, 20, win_team=200))
dump("match-EUW1_3.json", match("EUW1_3", 1765200000000, 180, 10))  # remake
dump("timeline-EUW1_1.json", timeline("EUW1_1", 10))
dump("timeline-EUW1_2.json", timeline("EUW1_2", 20))
dump("league-puuid-1.json", league(1, 900))
dump("league-puuid-6.json", league(6, 700))
dump("account-puuid-1.json", {"puuid": "puuid-1", "gameName": "Renamed1", "tagLine": "EUW"})
