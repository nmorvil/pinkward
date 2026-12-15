"""Summary of scripts/ratings-validation.sql: prints the tables of docs/ratings-validation.md and draws its charts.

    python3 scripts/ratings-validation.py <dir of the CSVs> <dir of the images>

Standard library only. Correlations are Pearson; "±" is a 95 % interval (Fisher z).
"""
import csv
import math
import os
import sys
from collections import defaultdict

out, img = sys.argv[1], sys.argv[2]
os.makedirs(img, exist_ok=True)
ROLES = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"]
SCHEMES = ["overall", "laning", "pred", "pred_stab"]


def rows(name):
    with open(f"{out}/{name}.csv") as f:
        return list(csv.DictReader(f))


def num(x):
    return None if x in ("", "NULL", None) else float(x)


def corr(xs, ys):
    pts = [(x, y) for x, y in zip(xs, ys) if x is not None and y is not None]
    n = len(pts)
    if n < 10:
        return None, n
    mx = sum(p[0] for p in pts) / n
    my = sum(p[1] for p in pts) / n
    sxy = sum((p[0] - mx) * (p[1] - my) for p in pts)
    sxx = sum((p[0] - mx) ** 2 for p in pts)
    syy = sum((p[1] - my) ** 2 for p in pts)
    if sxx == 0 or syy == 0:
        return None, n
    return sxy / math.sqrt(sxx * syy), n


def ci(r, n):
    if r is None or n < 10:
        return "n/a"
    z, se = math.atanh(max(min(r, 0.999), -0.999)), 1 / math.sqrt(n - 3)
    lo, hi = math.tanh(z - 1.96 * se), math.tanh(z + 1.96 * se)
    return f"{r:+.3f} [{lo:+.2f}, {hi:+.2f}]"


def partial(rxy, rxz, ryz):
    """Correlation of x and y once z is accounted for."""
    if None in (rxy, rxz, ryz):
        return None
    return (rxy - rxz * ryz) / math.sqrt((1 - rxz**2) * (1 - ryz**2))


def ceiling(wr, n):
    """Highest correlation any predictor can reach with observed win rates: binomial noise caps it."""
    m = len(wr)
    if m < 2:
        return 0.0, 0.0
    mean = sum(wr) / m
    var = sum((w - mean) ** 2 for w in wr) / (m - 1)
    if var == 0:
        return 0.0, 0.0
    noise = sum(w * (1 - w) / (k - 1) for w, k in zip(wr, n)) / m
    true = max(var - noise, 0)
    return math.sqrt(true / var), math.sqrt(true)


meta = rows("meta")[0]
print(f"# data: {meta}\n")

# --- time design -----------------------------------------------------------------------------------------------------
ev = rows("time_eval")
by = defaultdict(dict)  # (player, role) -> fields + scores
for r in ev:
    k = (r["player_id"], r["role"])
    d = by[k]
    d.update(role=r["role"], half=int(r["half"]), n_a=num(r["n_a"]), wr_a=num(r["wr_a"]), n_b=num(r["n_b"]),
             wr_b=num(r["wr_b"]), wr_a_all=num(r["wr_a_all"]))
    d[r["rating"]] = num(r["score"])

print("## Time design: rating before the split vs win rate after it (same role), judged on half 1\n")
print("| role | players | ceiling | past WR (role) | past WR (all) | " + " | ".join(SCHEMES) + " | overall given past WR |")
print("|---|---|---|---|---|" + "---|" * len(SCHEMES) + "---|")
chart = {}
for role in ROLES + ["all"]:
    pl = [d for d in by.values() if d["half"] == 1 and (role == "all" or d["role"] == role)]
    if not pl:
        continue
    y = [d["wr_b"] for d in pl]
    c, sd = ceiling(y, [d["n_b"] for d in pl])
    r_wr, n = corr([d["wr_a"] for d in pl], y)
    r_wr_all, _ = corr([d["wr_a_all"] for d in pl], y)
    cells, rs = [], {}
    for s in SCHEMES:
        r, ns = corr([d.get(s) for d in pl], y)
        rs[s] = r
        cells.append(ci(r, ns))
    r_xz, _ = corr([d.get("overall") for d in pl], [d["wr_a"] for d in pl])
    p = partial(rs["overall"], r_xz, r_wr)
    chart[role] = {"past WR": r_wr, **rs}
    ps = f"{p:+.3f}" if p is not None else "n/a"
    print(f"| {role} | {n} | {c:.2f} (true SD {sd:.3f}) | {ci(r_wr, n)} | {ci(r_wr_all, n)} | " + " | ".join(cells) + f" | {ps} |")

# --- lp design -------------------------------------------------------------------------------------------------------
lp = rows("lp_eval")
byp = defaultdict(dict)
for r in lp:
    d = byp[r["player_id"]]
    d.update({k: (num(v) if k not in ("role", "tier0", "rating", "player_id") else v) for k, v in r.items()})
    d[r["rating"]] = num(r["score"])
print("\n## LP design: rating before T0 vs ranked results after it (main role, all roles pooled), half 1\n")
apex = lambda d: d["tier0"] in ("MASTER", "GRANDMASTER", "CHALLENGER")
for label, keep, target, cond in [
    ("LP gained, >= 3 games", lambda d: True, "d_lp", lambda d: d["d_games"] >= 3),
    ("LP per game, >= 3 games", lambda d: True, "lp_pg", lambda d: d["d_games"] >= 3),
    ("win rate, >= 10 games", lambda d: True, "d_wr", lambda d: d["d_games"] >= 10),
    ("win rate, >= 10 games, Master+", apex, "d_wr", lambda d: d["d_games"] >= 10),
]:
    pl = [d for d in byp.values() if d["half"] == 1 and keep(d) and cond(d)]
    if not pl:
        print(f"- **{label}**: no players")
        continue
    for d in pl:
        d["lp_pg"] = d["d_lp"] / d["d_games"] if d["d_games"] else None
    y = [d[target] for d in pl]
    cells = []
    for pred in ["ladder0", "season_wr", "wr_a"] + SCHEMES:
        r, n = corr([d.get(pred) for d in pl], y)
        cells.append(f"{pred}: {ci(r, n)}")
    extra = ""
    if target == "d_wr":
        c, sd = ceiling(y, [d["d_games"] for d in pl])
        extra = f", ceiling {c:.2f}"
    print(f"- **{label}** ({len(pl)} players{extra}): " + "; ".join(cells))
    if target in ("d_lp", "d_wr"):
        for role in ROLES:
            rp = [d for d in pl if d["role"] == role]
            if len(rp) < 20:
                continue
            ry = [d[target] for d in rp]
            rcells = []
            for pred in ["ladder0", "season_wr", "wr_a"] + SCHEMES:
                r, n = corr([d.get(pred) for d in rp], ry)
                rcells.append(f"{pred}: {ci(r, n)}")
            print(f"  - _{role}_ ({len(rp)} players): " + "; ".join(rcells))

# --- metrics ---------------------------------------------------------------------------------------------------------
ms = rows("metric_stats")
agg = defaultdict(lambda: {"n": 0, "zr": 0.0, "zs": 0.0, "zw": 0.0, "ns": 0, "nf": 0})


def z(r):
    return math.atanh(max(min(r, 0.999), -0.999))


for r in ms:
    a = agg[(r["role"], r["metric"])]
    n, ns = int(r["n"]), int(r["n_stability"])
    if r["r_future"] not in ("", "NULL"):
        a["zr"] += z(float(r["r_future"])) * (n - 3)
        a["zw"] += z(float(r["r_same_window"])) * (n - 3)
        a["nf"] += n - 3
        a["n"] += n
    if r["stability"] not in ("", "NULL") and ns > 10:
        a["zs"] += z(float(r["stability"])) * (ns - 3)
        a["ns"] += ns - 3
weights = defaultdict(dict)
for r in rows("weights"):
    weights[(r["rating"], r["role"])][r["metric"]] = float(r["weight"])
print("\n## Metrics (both halves): r with future WR, stability, r with same-window WR\n")
scatter = []
for role in ROLES:
    lst = []
    for (ro, m), a in agg.items():
        if ro != role or a["nf"] <= 0:
            continue
        rf = math.tanh(a["zr"] / a["nf"])
        st = math.tanh(a["zs"] / a["ns"]) if a["ns"] else None
        rw = math.tanh(a["zw"] / a["nf"])
        lst.append((rf, m, st, rw, a["n"]))
        scatter.append((role, m, rf, st))
    lst.sort(reverse=True)
    print(f"\n### {role}\n\n| metric | players | r future WR | stability | r same-window WR | overall | pred_stab |\n|---|---|---|---|---|---|---|")
    for rf, m, st, rw, n in lst:
        wo = weights[("overall", role)].get(m, "")
        wp = weights[("pred_stab", role)].get(m, "")
        print(f"| {m} | {n} | {ci(rf, n)} | {st:.2f} | {rw:+.2f} | {wo} | {wp} |" if st is not None else
              f"| {m} | {n} | {ci(rf, n)} | n/a | {rw:+.2f} | {wo} | {wp} |")

print("\n## Proposed weights (derived on half 0)\n")
for s in ("pred", "pred_stab"):
    for role in ROLES:
        w = sorted(weights[(s, role)].items(), key=lambda kv: -kv[1])
        print(f"- {s} {role}: " + ", ".join(f"{m} = {v:g}" for m, v in w))

# --- engine check, tops ----------------------------------------------------------------------------------------------
print("\n## Recomputation vs engine (all games)\n")
for r in rows("engine_check"):
    print(f"- {r['rating']} {r['role']}: {r['n']} players, r = {float(r['r_engine']):.6f}, max diff {float(r['max_diff']):.2f}")

al = rows("all_scores")
sc = defaultdict(dict)
info = {}
for r in al:
    sc[(r["rating"], r["role"])][r["player_id"]] = float(r["score"])
    info[r["player_id"]] = (r["riot_id"], num(r["ladder"]), float(r["wr"]), int(r["n"]))


def rank_corr(a, b):
    keys = [k for k in a if k in b]
    ra = {k: i for i, k in enumerate(sorted(keys, key=lambda k: a[k]))}
    rb = {k: i for i, k in enumerate(sorted(keys, key=lambda k: b[k]))}
    return corr([ra[k] for k in keys], [rb[k] for k in keys])


print("\n## Tops (every game, players with >= 20 games in their main role)\n")
print("| role | players | rank corr overall/pred_stab | top 20 in common | top 20 overall: LP, WR | top 20 pred_stab: LP, WR |")
print("|---|---|---|---|---|---|")
tops = {}
for role in ROLES:
    a, b = sc[("overall", role)], sc[("pred_stab", role)]
    if not a or not b:
        continue
    rc, n = rank_corr(a, b)
    ta = sorted(a, key=lambda k: -a[k])[:20]
    tb = sorted(b, key=lambda k: -b[k])[:20]
    tops[role] = (ta, tb)

    def summary(t):
        lps = [info[k][1] for k in t if info[k][1] is not None]
        return f"{sum(lps) / len(lps):.0f} LP, {sum(info[k][2] for k in t) / len(t):.1%}" if lps else "n/a"

    print(f"| {role} | {n} | {rc:.2f} | {len(set(ta) & set(tb))} | {summary(ta)} | {summary(tb)} |")
for role, (ta, tb) in tops.items():
    print(f"\n{role} top 10 overall -> pred_stab:")
    for i in range(10):
        x, y = info[ta[i]], info[tb[i]]
        print(f"  {i + 1:2}. {x[0]} ({x[3]} g, {x[2]:.0%}, {x[1]})  |  {y[0]} ({y[3]} g, {y[2]:.0%}, {y[1]})")

# --- charts ----------------------------------------------------------------------------------------------------------
COLORS = {"past WR": "#52514e", "overall": "#2a78d6", "laning": "#eb6834", "pred": "#1baf7a", "pred_stab": "#6250d6"}


def bars_svg(path, data, title):
    groups = [g for g in ROLES + ["all"] if g in data]
    series = list(COLORS)
    vals = [v for g in groups for v in data[g].values() if v is not None]
    if not vals:
        return
    lo, hi = min(min(vals), 0) - 0.02, max(max(vals), 0) + 0.02
    w, h, left, top, bottom = 760, 320, 50, 40, 60
    pw, ph = w - left - 10, h - top - bottom
    y = lambda v: top + ph * (hi - v) / (hi - lo)
    gw = pw / len(groups)
    bw = (gw - 16) / len(series)
    s = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" font-family="sans-serif" font-size="12">',
         f'<rect width="{w}" height="{h}" fill="#fcfcfb"/>',
         f'<text x="{left}" y="20" fill="#0b0b0b" font-size="14">{title}</text>']
    t = math.floor(lo * 20) / 20
    while t <= hi:
        s.append(f'<line x1="{left}" x2="{w - 10}" y1="{y(t):.1f}" y2="{y(t):.1f}" stroke="#e4e3df"/>'
                 f'<text x="{left - 6}" y="{y(t) + 4:.1f}" text-anchor="end" fill="#52514e">{t:+.2f}</text>')
        t += 0.05
    s.append(f'<line x1="{left}" x2="{w - 10}" y1="{y(0):.1f}" y2="{y(0):.1f}" stroke="#52514e"/>')
    for gi, g in enumerate(groups):
        x0 = left + gi * gw + 8
        for si, k in enumerate(series):
            v = data[g].get(k)
            if v is None:
                continue
            x = x0 + si * bw
            y0, y1 = sorted((y(0), y(v)))
            s.append(f'<rect x="{x + 1:.1f}" y="{y0:.1f}" width="{bw - 2:.1f}" height="{max(y1 - y0, 1):.1f}" rx="2" fill="{COLORS[k]}"><title>{g} {k}: {v:+.3f}</title></rect>')
        s.append(f'<text x="{x0 + (gw - 16) / 2:.1f}" y="{top + ph + 16}" text-anchor="middle" fill="#0b0b0b">{g}</text>')
    for si, k in enumerate(series):
        x = left + si * 130
        s.append(f'<rect x="{x}" y="{h - 22}" width="10" height="10" rx="2" fill="{COLORS[k]}"/>'
                 f'<text x="{x + 14}" y="{h - 13}" fill="#52514e">{k}</text>')
    s.append("</svg>")
    with open(path, "w") as f:
        f.write("\n".join(s))


bars_svg(f"{img}/ratings-validation-time.svg", chart,
         "Correlation with the win rate after the split (half 1 of the players)")


def scatter_svg(path, pts):
    w, h, left, top, bottom = 760, 380, 50, 40, 50
    pts = [p for p in pts if p[3] is not None]
    if not pts:
        return
    pw, ph = w - left - 130, h - top - bottom
    xlo, xhi, ylo, yhi = 0, 1, min(min(p[2] for p in pts), -0.05), max(max(p[2] for p in pts), 0.05)
    X = lambda v: left + pw * (v - xlo) / (xhi - xlo)
    Y = lambda v: top + ph * (yhi - v) / (yhi - ylo)
    cols = dict(zip(ROLES, ["#2a78d6", "#eb6834", "#1baf7a", "#eda100", "#6250d6"]))
    s = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" font-family="sans-serif" font-size="12">',
         f'<rect width="{w}" height="{h}" fill="#fcfcfb"/>',
         f'<text x="{left}" y="20" fill="#0b0b0b" font-size="14">Each metric and role: stability (x) and correlation with future win rate (y)</text>',
         f'<line x1="{left}" x2="{left + pw}" y1="{Y(0):.1f}" y2="{Y(0):.1f}" stroke="#52514e"/>']
    for t in (0, 0.25, 0.5, 0.75, 1):
        s.append(f'<text x="{X(t):.1f}" y="{top + ph + 16}" text-anchor="middle" fill="#52514e">{t:g}</text>')
    t = math.ceil(ylo * 20) / 20
    while t <= yhi:
        s.append(f'<text x="{left - 6}" y="{Y(t) + 4:.1f}" text-anchor="end" fill="#52514e">{t:+.2f}</text>')
        t += 0.05
    for role, m, rf, st in pts:
        s.append(f'<circle cx="{X(st):.1f}" cy="{Y(rf):.1f}" r="4" fill="{cols[role]}" stroke="#fcfcfb" stroke-width="2"><title>{role} {m}: r {rf:+.3f}, stability {st:.2f}</title></circle>')
    for i, role in enumerate(ROLES):
        s.append(f'<circle cx="{left + pw + 30}" cy="{top + 10 + i * 20}" r="5" fill="{cols[role]}"/>'
                 f'<text x="{left + pw + 40}" y="{top + 14 + i * 20}" fill="#52514e">{role}</text>')
    s.append(f'<text x="{left + pw / 2}" y="{h - 8}" text-anchor="middle" fill="#52514e">stability (window before vs after the split)</text>')
    s.append("</svg>")
    with open(path, "w") as f:
        f.write("\n".join(s))


scatter_svg(f"{img}/ratings-validation-metrics.svg", scatter)
