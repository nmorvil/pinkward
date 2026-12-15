#!/usr/bin/env python3
"""Rewrites the first mock snapshot (web/src/mock/, old API shape) to the API v2 contract (task J).

One-shot and idempotent: a file already in the new shape is left alone. What the new API has and the
old snapshot did not is invented here and marked MOCK: `direction: none`, `featured`,
`reference_players`, `tracked`. The period and champion filters are simulated by `web/src/data/mock.ts`.
"""
import glob, json, os

root = os.path.join(os.path.dirname(__file__), "..", "web", "src", "mock")
MIN_GAMES = 10
NONE = {
    "lane_first_back", "prof_first_back_gold", "prof_pool_size", "prof_top_champions_share", "prof_off_role",
    "vis_blue_trinket_time", "fight_damage_taken_per_min", "fight_damage_taken_share", "eco_jungle_share",
    "prof_new_champion",
}
FEATURED = {
    "gold_diff_15", "cs_per_min_10", "fight_damage_per_min", "kill_participation", "surv_deaths", "obj_presence",
    "vis_wards_per_min", "eco_gold_share", "prof_pool_size", "prof_comeback", "wp_wpa_per_min", "wp_open_kills",
}
REFERENCE_PLAYERS = 1200  # MOCK: the real API gives the size of the reference of each metric


def load(path):
    with open(path) as f:
        return json.load(f)


def save(path, data):
    with open(path, "w") as f:
        json.dump(data, f, separators=(",", ":"), ensure_ascii=False)


def direction(metric, higher):
    return "none" if metric in NONE else ("higher" if higher else "lower")


metrics_path = os.path.join(root, "metrics.json")
catalog = load(metrics_path)
if "higher_is_better" in catalog[0]:
    catalog = [
        {
            "metric": m["metric"], "label": m["label"], "description": m["description"], "unit": m["unit"],
            "category": m["category"], "grain": m["grain"],
            "direction": direction(m["metric"], m["higher_is_better"]), "featured": m["metric"] in FEATURED,
        }
        for m in catalog
    ]
    save(metrics_path, catalog)
by_metric = {m["metric"]: m for m in catalog}
flipped = {m for m in NONE if m in by_metric}  # was "lower is better": its stored percentile is inverted


def raw_percentile(metric, pct, old_lower):
    """`none` metrics carry the position in the distribution: undo the inversion of the lower-is-better ones."""
    if pct is None:
        return None
    return round(100 - pct, 1) if metric in old_lower else pct


old_lower = {
    "fight_damage_taken_per_min", "fight_damage_taken_share", "lane_first_back", "vis_blue_trinket_time",
    "prof_first_back_gold",
}  # the ones of NONE that the old catalog had as lower-is-better

players_path = os.path.join(root, "players.json")
players = load(players_path)
if isinstance(players, list):
    tracked = {os.path.basename(p)[:-5] for p in glob.glob(os.path.join(root, "player", "*.json"))}
    out = []
    for p in players:
        pcts = {}
        for k, s in p["metrics"].items():
            if k not in by_metric or s["percentile"] is None or s["games"] < MIN_GAMES:
                continue
            pcts[k] = raw_percentile(k, s["percentile"], old_lower) if k in NONE else s["percentile"]
        out.append({
            "puuid": p["puuid"], "riot_id": p["riot_id"], "main_role": p["main_role"], "tier": p["tier"],
            "rank": p["rank"], "league_points": p["league_points"], "games": p["games"], "winrate": p["winrate"],
            "tracked": p["puuid"] in tracked, "percentiles": pcts,
        })
    save(players_path, {"total": len(out), "players": out})

for path in glob.glob(os.path.join(root, "player", "*.json")):
    d = load(path)
    if "metrics_by_role" not in d:
        continue
    roles = {}
    for m in d["metrics_by_role"]:
        roles[m["role"]] = max(roles.get(m["role"], 0), m["games"])
    champs = load(os.path.join(root, "champions", os.path.basename(path)))
    by_role = [
        {
            "metric": m["metric"], "role": m["role"], "games": m["games"], "avg_value": m["avg_value"],
            "stddev": m["stddev"],
            "percentile": raw_percentile(m["metric"], m["percentile"], old_lower) if m["metric"] in NONE else m["percentile"],
            "reference_players": REFERENCE_PLAYERS,
        }
        for m in d["metrics_by_role"] if m["metric"] in by_metric
    ]
    main = d["main_role"]
    detail = {
        "puuid": d["puuid"], "riot_id": d["riot_id"], "main_role": main, "tier": d["tier"], "rank": d["rank"],
        "league_points": d["league_points"], "games": d["games"], "winrate": d["winrate"],
        "roles": sorted(({"role": r, "games": g} for r, g in roles.items()), key=lambda x: -x["games"]),
        "champions": [
            {"champion_name": c["champion_name"], "champion_id": c["champion_id"], "games": c["games"]} for c in champs
        ],
        "metrics": [m for m in by_role if m["role"] == main],
        "recent_games": d["recent_games"],
        # MOCK only: the metrics of the other roles, for the `role` parameter (the real API answers one role at a time).
        "mock_metrics_by_role": by_role,
    }
    save(path, detail)
print("ok")
