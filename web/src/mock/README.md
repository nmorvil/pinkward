# Front-end mock snapshot

API answers from a local `pinkward serve`, used by the mock transport (`?mock=1`, `web/src/data/mock.ts`), the unit
tests and the end-to-end journeys (`web/scripts/e2e.mjs`). The interface runs on it without a server or the network.

- `players.json`: `GET /api/players` (the sample players page).
- `player/<puuid>.json`, `champions/<puuid>.json`, `duos/<puuid>.json`, `rank-history/<puuid>.json`: the detail
  endpoints of the tracked players.
- `metrics.json`, `categories.json`, `ratings.json`: the API catalogues.
- `champion-list.json`: Community Dragon's champion summary.

Recorded by `scripts/mock-snapshot.py` run against a running `pinkward serve`; the catalogues are kept alongside it.
The script anonymises identities before saving: every puuid becomes a deterministic `mock-puuid-…` id and every Riot
ID a fictional name with a `#MOCK` tag (for example `Ashen Lantern#MOCK`), in every payload, duo partner and detail
file name. **The identities in this folder are fictional**: no real Riot ID or puuid is published. Stats, ranks and
champions are the recorded data.

`python3 scripts/mock-snapshot.py --anonymize [dir]` applies the same anonymisation in place to an existing snapshot.
