#!/usr/bin/env python3
"""Builds the frozen set `scripts/perf-check.sh` measures, from a collection, with hard links (never copies, never
writes in the collection).

Usage: python3 scripts/perf-set.py [--from data/riot] [--lots 3] [out_dir]   # out_dir defaults to $PERF_SET

`base/` gets the first `--lots` lots of the match tables (and the league, account and item lots collected until then),
`held/` the next lot of the match tables: the full pass computes `base/`, the incremental pass adds `held/`.
Keep the set once made: budgets only mean something on the same data.
"""
import argparse
import os
import sys

MATCH_TABLES = ["riot_matches", "riot_participants", "riot_teams", "riot_frames", "riot_events", "riot_kill_damage"]
OTHER_TABLES = ["riot_league", "riot_accounts", "riot_items"]


def lots(src, table):
    root = os.path.join(src, table)
    if not os.path.isdir(root):
        return []
    found = []
    for part in os.listdir(root):
        for name in os.listdir(os.path.join(root, part)):
            if name.endswith(".parquet"):
                found.append((name, part))
    return sorted(found)


def link(src, out, table, name, part):
    os.makedirs(os.path.join(out, table, part), exist_ok=True)
    os.link(os.path.join(src, table, part, name), os.path.join(out, table, part, name))


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--from", dest="src", default="data/riot", help="the collection's riot_* tables")
    parser.add_argument("--lots", type=int, default=3, help="match lots in base/")
    parser.add_argument("out", nargs="?", default=os.environ.get("PERF_SET"))
    args = parser.parse_args()
    if not args.out:
        sys.exit("give an output directory or set PERF_SET")
    out = os.path.expanduser(args.out)
    if os.path.exists(out):
        sys.exit(f"{out} exists: a perf set is frozen, remove it first to make a new one")

    matches = lots(args.src, "riot_matches")
    if len(matches) < args.lots + 1:
        sys.exit(f"{len(matches)} match lots in {args.src}: {args.lots + 1} needed ({args.lots} + 1 held)")
    last = matches[args.lots - 1][0]
    for table in MATCH_TABLES:
        table_lots = lots(args.src, table)
        for name, part in table_lots[: args.lots]:
            link(args.src, os.path.join(out, "base"), table, name, part)
        name, part = table_lots[args.lots]
        link(args.src, os.path.join(out, "held"), table, name, part)
    for table in OTHER_TABLES:
        for name, part in lots(args.src, table):
            if name <= last:
                link(args.src, os.path.join(out, "base"), table, name, part)
    print(f"perf set {out}: {args.lots} lots up to {last}, held {matches[args.lots][0]}")


if __name__ == "__main__":
    main()
