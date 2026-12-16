#!/usr/bin/env python3
"""Records the API responses used by the front-end mocks (web/src/mock/).

Usage: start `pinkward serve`, then `python3 scripts/mock-snapshot.py [base_url] [out_dir]`.
Keeps every player when the list stays under 2 MB, else the 500 with most games plus the tracked ones
(the tracked set is the list in pinkward.toml; here: those listed first by `games`, see TRACKED_MAX).
The snapshot is anonymised: puuids become deterministic fake ids and Riot IDs fictional names, everywhere
(including detail file names and duo partners). To anonymise an existing snapshot in place:
`python3 scripts/mock-snapshot.py --anonymize [dir]`.
"""
import base64, glob, hashlib, json, os, shutil, sys, urllib.parse, urllib.request

TRACKED_MAX = 20
LIMIT = 2_000_000
PUUID_PREFIX = "mock-puuid-"
MOCK_TAG = "MOCK"

# Fictional, plausible names: two ordinary words, no esports handles.
ADJECTIVES = (
    "Amber", "Ashen", "Autumn", "Brave", "Breezy", "Bright", "Bubbly", "Calm", "Cheery", "Clever",
    "Cobalt", "Copper", "Cosmic", "Crimson", "Daring", "Drowsy", "Dusty", "Eager", "Emerald", "Feral",
    "Frosty", "Fuzzy", "Gentle", "Golden", "Grumpy", "Hollow", "Humble", "Icy", "Ivory", "Jade",
    "Jolly", "Jumpy", "Keen", "Kindly", "Lazy", "Lonely", "Lucky", "Lunar", "Mellow", "Misty",
    "Mossy", "Nimble", "Odd", "Pale", "Patient", "Plucky", "Polite", "Proud", "Quiet", "Rapid",
    "Rusty", "Sable", "Scarlet", "Shy", "Silent", "Silver", "Sleepy", "Snug", "Solar", "Spring",
    "Stormy", "Sunny", "Swift", "Tame", "Tidy", "Tiny", "Velvet", "Violet", "Vivid", "Wandering",
    "Wild", "Winter", "Witty", "Wobbly", "Zany",
)
NOUNS = (
    "Acorn", "Badger", "Beacon", "Biscuit", "Bramble", "Cactus", "Canyon", "Catnip", "Cedar", "Cinder",
    "Clover", "Compass", "Coral", "Cricket", "Daisy", "Drizzle", "Dune", "Ember", "Falcon", "Fennel",
    "Fern", "Finch", "Flounder", "Ginger", "Gnome", "Grotto", "Harbor", "Hazel", "Heron", "Kettle",
    "Kiwi", "Lagoon", "Lantern", "Linnet", "Mantis", "Maple", "Marrow", "Meadow", "Mitten", "Moth",
    "Noodle", "Osprey", "Otter", "Pebble", "Pepper", "Pigeon", "Poppy", "Puddle", "Puffin", "Quail",
    "Radish", "Raven", "Reed", "Ripple", "Robin", "Shell", "Sparrow", "Sprout", "Squirrel", "Starling",
    "Teapot", "Thicket", "Thistle", "Topaz", "Tumble", "Turtle", "Waffle", "Walnut", "Whisker", "Willow",
    "Wren",
)
NAMES = tuple(f"{a} {n}#{MOCK_TAG}" for a in ADJECTIVES for n in NOUNS)


def fake_puuid(puuid):
    digest = hashlib.sha512(("pinkward-mock-puuid:" + puuid).encode()).digest()
    token = base64.urlsafe_b64encode(digest).decode().rstrip("=")
    return PUUID_PREFIX + token[:78 - len(PUUID_PREFIX)]


def riot_id_map(riot_ids):
    mapping, used = {}, set()
    for old in sorted(riot_ids):
        start = int.from_bytes(hashlib.sha512(("pinkward-mock-riot:" + old).encode()).digest()[:8], "big")
        for k in range(len(NAMES)):
            candidate = NAMES[(start + k) % len(NAMES)]
            if candidate not in used:
                mapping[old] = candidate
                used.add(candidate)
                break
        else:
            raise ValueError("not enough fictional names")
    return mapping


def identities(payloads):
    puuids, riot_ids = set(), set()

    def walk(value):
        if isinstance(value, dict):
            if isinstance(value.get("puuid"), str):
                puuids.add(value["puuid"])
            if isinstance(value.get("riot_id"), str):
                riot_ids.add(value["riot_id"])
            for item in value.values():
                walk(item)
        elif isinstance(value, list):
            for item in value:
                walk(item)

    for payload in payloads:
        walk(payload)
    return puuids, riot_ids


def identity_maps(payloads):
    puuids, riot_ids = identities(payloads)
    pmap = {p: fake_puuid(p) for p in puuids}
    rmap = riot_id_map(riot_ids)
    replacements = tuple(sorted((*pmap.items(), *rmap.items()), key=lambda kv: -len(kv[0])))
    return pmap, rmap, replacements


def anonymize(value, pmap, rmap, replacements):
    if isinstance(value, dict):
        return {k: anonymize(v, pmap, rmap, replacements) for k, v in value.items()}
    if isinstance(value, list):
        return [anonymize(v, pmap, rmap, replacements) for v in value]
    if isinstance(value, str):
        if value in pmap:
            return pmap[value]
        if value in rmap:
            return rmap[value]
        # A field that embeds an identity (duo strings, future fields) still gets rewritten.
        if "#" in value or len(value) >= len(PUUID_PREFIX) + 40:
            for old, new in replacements:
                if old in value:
                    value = value.replace(old, new)
        return value
    return value


def get(base, path):
    with urllib.request.urlopen(base + path) as r:
        return json.load(r)


def write_json(path, data):
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(data, f, separators=(",", ":"), ensure_ascii=False)
    return os.path.getsize(path)


def save(out, name, data):
    return write_json(os.path.join(out, name), data)


def record(base, out):
    players = get(base, "/api/players?sort=games&limit=500")
    roster = players["players"] if isinstance(players, dict) else players
    if len(json.dumps(players)) > LIMIT:
        roster = roster[:500]
        players = {**players, "players": roster} if isinstance(players, dict) else roster
    metrics = get(base, "/api/metrics")
    details = []
    # The detail endpoints exist for the tracked players: the most played ones stand in for them.
    for p in roster[:TRACKED_MAX]:
        q = urllib.parse.quote(p["puuid"], safe="")
        for suffix, name in (("", "player"), ("/champions", "champions"), ("/duos", "duos"), ("/rank-history", "rank-history")):
            details.append((p["puuid"], name, get(base, f"/api/players/{q}{suffix}")))
    pmap, rmap, replacements = identity_maps([players, metrics] + [d for _, _, d in details])
    save(out, "players.json", anonymize(players, pmap, rmap, replacements))
    save(out, "metrics.json", anonymize(metrics, pmap, rmap, replacements))
    for name in ("player", "champions", "duos", "rank-history"):
        shutil.rmtree(os.path.join(out, name), ignore_errors=True)
    for old_puuid, name, data in details:
        save(out, f"{name}/{pmap[old_puuid]}.json", anonymize(data, pmap, rmap, replacements))
    print(f"{len(roster)} players, detail for {min(len(roster), TRACKED_MAX)}, {len(pmap)} puuids and {len(rmap)} Riot IDs anonymised")


def anonymize_dir(directory):
    paths = sorted(glob.glob(os.path.join(directory, "**", "*.json"), recursive=True))
    files = []
    for path in paths:
        with open(path, encoding="utf-8") as f:
            files.append((os.path.relpath(path, directory), json.load(f)))
    puuids, riot_ids = identities([data for _, data in files])
    if (puuids or riot_ids) and all(p.startswith(PUUID_PREFIX) for p in puuids) and all(r.endswith("#" + MOCK_TAG) for r in riot_ids):
        print(f"{directory}: identities already fictional ({len(puuids)} puuids, {len(riot_ids)} Riot IDs)")
        return
    pmap, rmap, replacements = identity_maps([data for _, data in files])
    kept = set()
    for rel, data in files:
        stem = os.path.splitext(os.path.basename(rel))[0]
        new_rel = os.path.join(os.path.dirname(rel), pmap.get(stem, stem) + ".json")
        new_data = anonymize(data, pmap, rmap, replacements)
        if new_rel == rel and new_data == data:
            kept.add(rel)
            continue
        write_json(os.path.join(directory, new_rel), new_data)
        kept.add(new_rel)
    for rel, _ in files:
        if rel not in kept:
            os.remove(os.path.join(directory, rel))
    print(f"anonymised {directory}: {len(pmap)} puuids, {len(rmap)} Riot IDs")


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "--anonymize":
        anonymize_dir(sys.argv[2] if len(sys.argv) > 2 else "web/src/mock")
    else:
        record(
            sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8080",
            sys.argv[2] if len(sys.argv) > 2 else "web/src/mock",
        )
