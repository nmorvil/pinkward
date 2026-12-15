#!/usr/bin/env python3
"""Records the API responses used by the front-end mocks (web/src/mock/).

Usage: start `pinkward serve`, then `python3 scripts/mock-snapshot.py [base_url] [out_dir]`.
Keeps every player when the list stays under 2 MB, else the 500 with most games plus the tracked ones
(the tracked set is the list in pinkward.toml; here: those listed first by `games`, see TRACKED_MAX).
"""
import json, os, sys, urllib.parse, urllib.request

base = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080"
out = sys.argv[2] if len(sys.argv) > 2 else "web/src/mock"
TRACKED_MAX = 20
LIMIT = 2_000_000


def get(path):
    with urllib.request.urlopen(base + path) as r:
        return json.load(r)


def save(name, data):
    path = os.path.join(out, name)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        json.dump(data, f, separators=(",", ":"), ensure_ascii=False)
    return os.path.getsize(path)


players = get("/api/players")
if len(json.dumps(players)) > LIMIT:
    players = players[:500]  # already ordered by games, descending
save("players.json", players)
save("metrics.json", get("/api/metrics"))
# The detail endpoints exist for the tracked players: the most played ones stand in for them.
for p in players[:TRACKED_MAX]:
    q = urllib.parse.quote(p["puuid"], safe="")
    for suffix, name in (("", "player"), ("/champions", "champions"), ("/duos", "duos"), ("/rank-history", "rank-history")):
        save(f"{name}/{p['puuid']}.json", get(f"/api/players/{q}{suffix}"))
print(f"{len(players)} players, detail for {min(len(players), TRACKED_MAX)}")
