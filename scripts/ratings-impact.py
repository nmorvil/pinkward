"""Summary of scripts/ratings-impact.sql: prints the tables of docs/ratings-impact.md and writes charts.html.

    python3 scripts/ratings-impact.py <dir of the CSVs> <dir of the images>

Standard library only. Correlations are Pearson; "±" is a 95 % interval (Fisher z). The PNG charts are rendered from
charts.html by scripts/ratings-impact-charts.mjs (Playwright, on the build machine).
"""
import csv
import html
import math
import os
import sys
from collections import defaultdict

out, img = sys.argv[1], sys.argv[2]
os.makedirs(img, exist_ok=True)
ROLES = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"]
RATINGS = ["overall", "laning", "wpa_only", "imp_auto", "imp_auto_stab"]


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
    return f"{r:+.3f} [{math.tanh(z - 1.96 * se):+.2f}, {math.tanh(z + 1.96 * se):+.2f}]"


def partial(rxy, rxz, ryz):
    if None in (rxy, rxz, ryz):
        return None
    d = (1 - rxz**2) * (1 - ryz**2)
    return (rxy - rxz * ryz) / math.sqrt(d) if d > 0 else None


def z(r):
    return math.atanh(max(min(float(r), 0.999), -0.999))


meta = rows("meta")[0]
print(f"# data: {meta}\n")

# ---------------------------------------------------------------------------------------------------------------------
# WPA target: stability, split-half reliability, teammates
# ---------------------------------------------------------------------------------------------------------------------
ts = {r["role"]: r for r in rows("target_stats")}
rel = {(r["w"], r["role"]): r for r in rows("reliability")}
print("## Target: WPA per minute, stability and reliability\n")
print("| role | players | r WPA A/B | r WR A/B | split-half A WPA (SB) | split-half B WPA (SB) | split-half A WR (SB) |")
print("|---|---:|---|---|---|---|---|")
for role in ROLES:
    t = ts[role]
    def sb(w, k):
        r = num(rel[(w, role)][k])
        return r, (2 * r / (1 + r) if r is not None else None)
    a_w, a_wsb = sb("A", "split_wpa")
    b_w, b_wsb = sb("B", "split_wpa")
    a_r, a_rsb = sb("A", "split_wr")
    fmt = lambda x: "n/a" if x is None else f"{x:.3f}"
    print(f"| {role} | {t['players']} | {fmt(num(t['r_wpa']))} | {fmt(num(t['r_wr']))} | "
          f"{fmt(a_w)} ({fmt(a_wsb)}) | {fmt(b_w)} ({fmt(b_wsb)}) | {fmt(a_r)} ({fmt(a_rsb)}) |")

tc = {r["role"]: r for r in rows("teammate_corr")}
tq = defaultdict(dict)
for r in rows("mate_quartile"):
    tq[r["role"]][int(r["q"])] = (num(r["mean_wpa"]), num(r["winrate"]), num(r["games"]))
td = {r["role"]: r for r in rows("teammate_diff")}
print("\n## Independence from teammates\n")
print("| role | r WPA / mate same game | r WR / mate same game | r WPA / mate other games | r WR / mate other games | "
      "in-player r WPA / mate | in-player r WR / mate | WPA strong-weak | WR strong-weak |")
print("|---|---|---|---|---|---|---|---|---|")
for role in ROLES:
    t, d = tc[role], td[role]
    print(f"| {role} | {num(t['r_wpa_mate_same']):+.3f} | {num(t['r_win_mate_same']):+.3f} | "
          f"{num(t['r_wpa_mate_loo']):+.3f} | {num(t['r_win_mate_loo']):+.3f} | "
          f"{num(t['r_within_wpa_mate_loo']):+.3f} | {num(t['r_within_win_mate_loo']):+.3f} | "
          f"{num(d['d_wpa']):+.3f} | {num(d['d_wr']):+.3f} |")
print("\n### Win rate and WPA by quartile of teammate quality (other games)\n")
print("| role | WPA q1 | q2 | q3 | q4 | WR q1 | q2 | q3 | q4 |")
print("|---|---|---|---|---|---|---|---|---|")
for role in ROLES:
    q = tq[role]
    print(f"| {role} | " + " | ".join(f"{q[i][0]:+.3f}" for i in range(1, 5)) + " | " +
          " | ".join(f"{q[i][1]:.3f}" for i in range(1, 5)) + " |")

# ---------------------------------------------------------------------------------------------------------------------
# WPA composition, role bias, event kinds
# ---------------------------------------------------------------------------------------------------------------------
wp = {r["role"]: r for r in rows("wpa_props")}
print("\n## WPA per role (points per minute) and its kill credit components (points per game)\n")
print("| role | games | mean | sd | median | negative games | killer | assist | deaths |")
print("|---|---:|---:|---:|---:|---:|---:|---:|---:|")
for role in ROLES:
    r = wp[role]
    print(f"| {role} | {r['games']} | {num(r['mean_wpa']):+.3f} | {num(r['sd_wpa']):.3f} | {num(r['median_wpa']):+.3f} | "
          f"{num(r['negative_frac']):.2f} | {num(r['killer_pts']):.1f} | {num(r['assist_pts']):.1f} | {num(r['death_pts']):.1f} |")

evk = rows("event_kinds")
print("\n## Event kinds: value and credited today\n")
print("| kind | events | sum |WPA| (M pts) | mean |WPA| pts | mean WPA pts | actor frac | assists frac | credited |")
print("|---|---:|---:|---:|---:|---:|---:|---|")
for r in evk:
    print(f"| {r['kind']} | {r['n']} | {num(r['sum_abs_M']):.2f} | {num(r['mean_abs_pts']):.2f} | "
          f"{num(r['mean_pts']):+.2f} | {num(r['actor_frac']):.2f} | {num(r['assist_frac']):.2f} | {r['credited']} |")

# ---------------------------------------------------------------------------------------------------------------------
# WPA correlations with other metrics; future predictors
# ---------------------------------------------------------------------------------------------------------------------
mw = {(r["role"], r["metric"]): r for r in rows("metric_wpa_corr")}
miss_metrics = ["gold_diff_15", "lane_xp_diff_15", "lane_cs_diff_15", "kill_participation",
                "fight_damage_per_min", "fight_damage_share", "surv_deaths", "vis_wards_per_min",
                "vis_control_wards", "vis_wards_killed_per_min", "obj_presence", "fight_teamfight_win_rate"]
print("\n## Same-game correlation: WPA per minute and other metrics (oriented)\n")
print("| metric | TOP | JUNGLE | MIDDLE | BOTTOM | UTILITY |")
print("|---|---|---|---|---|---|")
for m in miss_metrics:
    cells = []
    for role in ROLES:
        r = mw.get((role, m))
        cells.append(f"{num(r['r_wpa']):+.2f}" if r else "")
    print(f"| {m} | " + " | ".join(cells) + " |")

ms_rows = rows("metric_stats")
agg = defaultdict(lambda: {"zr": 0.0, "nwr": 0.0, "zst": 0.0, "ns": 0, "nf": 0, "n": 0})
for r in ms_rows:
    a = agg[(r["role"], r["metric"])]
    n, ns = int(r["n"]), int(r["n_stability"])
    if r["r_future_wpa"] not in ("", "NULL"):
        a["zr"] += z(r["r_future_wpa"]) * (n - 3)
        a["nwr"] += z(r["r_future_wr"]) * (n - 3) if r["r_future_wr"] not in ("", "NULL") else 0
        a["nf"] += n - 3
        a["n"] += n
    if r["stability"] not in ("", "NULL") and ns > 3:
        a["zst"] += z(r["stability"]) * (ns - 3)
        a["ns"] += ns - 3
ms = {}
for (role, m), a in agg.items():
    if a["nf"] <= 0:
        continue
    ms[(role, m)] = {
        "r_wpa": math.tanh(a["zr"] / a["nf"]),
        "r_wr": math.tanh(a["nwr"] / a["nf"]),
        "stability": math.tanh(a["zst"] / a["ns"]) if a["ns"] > 0 else None,
        "n": a["n"],
    }
print("\n## Metrics predicting future WPA per minute (both halves pooled)\n")
for role in ROLES:
    lst = sorted([(v["r_wpa"], m, v) for (ro, m), v in ms.items() if ro == role], reverse=True)
    print(f"\n### {role}\n")
    print("| metric | r future WPA | r future WR | stability | n |")
    print("|---|---:|---:|---:|---:|")
    for r_wpa, m, v in lst[:15]:
        print(f"| {m} | {r_wpa:+.3f} | {v['r_wr']:+.3f} | {v['stability']:.2f} | {int(v['n'])} |")

future_metrics = ["wp_wpa_per_min", "surv_deaths", "gold_diff_15", "lane_xp_diff_15", "kill_participation",
                  "fight_damage_per_min", "vis_wards_per_min", "obj_presence", "fight_teamfight_win_rate"]
print("\n### Selected metrics: future WPA (future win rate in parentheses)\n")
print("| metric | TOP | JUNGLE | MIDDLE | BOTTOM | UTILITY |")
print("|---|---|---|---|---|---|")
for m in future_metrics:
    cells = []
    for role in ROLES:
        v = ms.get((role, m))
        cells.append(f"{v['r_wpa']:+.2f} ({v['r_wr']:+.2f})" if v else "")
    print(f"| {m} | " + " | ".join(cells) + " |")

# ---------------------------------------------------------------------------------------------------------------------
# Weights
# ---------------------------------------------------------------------------------------------------------------------
weights = defaultdict(dict)
for r in rows("weights"):
    weights[(r["rating"], r["role"])][r["metric"]] = float(r["weight"])
print("\n## Automatic impact weights (derived on half 0, top 12 per role)\n")
for role in ROLES:
    w = sorted(weights[("imp_auto_stab", role)].items(), key=lambda kv: -kv[1])
    print(f"- **{role}**: " + ", ".join(f"{m} {v:g}" for m, v in w[:12]))

# ---------------------------------------------------------------------------------------------------------------------
# Ratings against future WPA and future WR
# ---------------------------------------------------------------------------------------------------------------------
te = rows("time_eval")
by = defaultdict(dict)
for r in te:
    k = (r["player_id"], r["role"])
    d = by[k]
    d["role"] = r["role"]
    for f in ("n_a", "wr_a", "wpa_a", "n_b", "wr_b", "wpa_b", "fold", "half"):
        d[f] = float(r[f]) if f not in ("fold", "half") else int(r[f])
    d[r["rating"]] = num(r["score"])
# role mean/sd of future WPA, for pooling roles
grp = defaultdict(list)
for d in by.values():
    grp[d["role"]].append(d["wpa_b"])
tstats = {}
for ro, vs in grp.items():
    mu = sum(vs) / len(vs)
    sd = math.sqrt(sum((v - mu) ** 2 for v in vs) / len(vs))
    tstats[ro] = (mu, sd)
for d in by.values():
    mu, sd = tstats[d["role"]]
    d["zwpa_b"] = (d["wpa_b"] - mu) / sd


def eval_group(pl):
    res = {}
    for rat in RATINGS:
        rw, n = corr([d.get(rat) for d in pl], [d["wpa_b"] for d in pl])
        rr, _ = corr([d.get(rat) for d in pl], [d["wr_b"] for d in pl])
        rwx, _ = corr([d.get(rat) for d in pl], [d["wpa_a"] for d in pl])
        rba, _ = corr([d["wpa_a"] for d in pl], [d["wpa_b"] for d in pl])
        res[rat] = (rw, rr, partial(rw, rwx, rba), n)
    rpast, n = corr([d["wpa_a"] for d in pl], [d["wpa_b"] for d in pl])
    return res, rpast, n


print("\n## Ratings judged on half 1: correlation with future WPA (future WR in the second column)\n")
print("| role | players | past WPA | " + " | ".join(RATINGS) + " |")
print("|---|---:|---:|---|" + "---|" * (len(RATINGS) - 1))
half1 = [d for d in by.values() if d["half"] == 1]
for role in ROLES:
    res, rpast, n = eval_group([d for d in half1 if d["role"] == role])
    cells = [f"{res[rat][0]:+.3f} ({res[rat][1]:+.3f})" for rat in RATINGS]
    print(f"| {role} | {n} | {rpast:+.3f} | " + " | ".join(cells) + " |")
res, rpast, n = eval_group(half1)
print(f"| **pooled (z)** | {n} | {rpast:+.3f} | " + " | ".join(f"{res[rat][0]:+.3f} ({res[rat][1]:+.3f})" for rat in RATINGS) + " |")

print("\n### Partial correlation with future WPA, controlling for past WPA (half 1)\n")
print("| role | players | " + " | ".join(RATINGS) + " |")
print("|---|---:|---|" + "---|" * (len(RATINGS) - 1))
for role in ROLES:
    res, rpast, n = eval_group([d for d in half1 if d["role"] == role])
    print(f"| {role} | {n} | " + " | ".join(f"{res[rat][2]:+.3f}" if res[rat][2] is not None else "n/a" for rat in RATINGS) + " |")

# Shrinkage of the direct WPA rating: reconstruct its percentile from score and n, then vary k.
print("\n### Direct WPA rating: shrinkage k (half 1, correlation with future WPA)\n")
print("| role | players | k=5 | k=10 | k=20 | k=40 |")
print("|---|---:|---:|---:|---:|---:|")
for role in ROLES:
    pl = [d for d in half1 if d["role"] == role]
    cells = []
    for k in (5, 10, 20, 40):
        xs = []
        for d in pl:
            s = d.get("wpa_only")
            if s is None or d["n_a"] <= 0:
                xs.append(None)
            else:
                pct = (s * (d["n_a"] + 5) - 250) / d["n_a"]
                xs.append((d["n_a"] * pct + k * 50) / (d["n_a"] + k))
        r, n = corr(xs, [d["wpa_b"] for d in pl])
        cells.append(f"{r:+.3f}" if r is not None else "n/a")
    print(f"| {role} | {len(pl)} | " + " | ".join(cells) + " |")

# Rank correlation of overall vs impact ratings (all judged players, window A, half 1)
def rank_corr(a, b):
    keys = [k for k in a if a[k] is not None and b.get(k) is not None]
    ra = {k: i for i, k in enumerate(sorted(keys, key=lambda k: a[k]))}
    rb = {k: i for i, k in enumerate(sorted(keys, key=lambda k: b[k]))}
    r, n = corr([ra[k] for k in keys], [rb[k] for k in keys])
    return r, n


print("\n### Rank correlation of ratings (half 1, window A)\n")
print("| role | players | overall / wpa_only | overall / imp_auto | overall / imp_auto_stab |")
print("|---|---:|---:|---:|---:|")
for role in ROLES + ["all"]:
    pl = [d for d in half1 if role == "all" or d["role"] == role]
    a = {str(i): d.get("overall") for i, d in enumerate(pl)}
    b = {str(i): d.get("wpa_only") for i, d in enumerate(pl)}
    c = {str(i): d.get("imp_auto") for i, d in enumerate(pl)}
    e = {str(i): d.get("imp_auto_stab") for i, d in enumerate(pl)}
    print(f"| {role} | {len(pl)} | {rank_corr(a, b)[0]:+.2f} | {rank_corr(a, c)[0]:+.2f} | {rank_corr(a, e)[0]:+.2f} |")

# ---------------------------------------------------------------------------------------------------------------------
# Attribution variants
# ---------------------------------------------------------------------------------------------------------------------
att = rows("attribution")
schemes = ["cur", "v05", "v075", "k035", "k065", "eq", "no_death", "act", "aa", "team"]
print("\n## Attribution variants: mean over roles of stability and future win-rate correlation\n")
print("| scheme | stability (mean) | future WR (mean) | BOTTOM stab | JUNGLE stab | MIDDLE stab | TOP stab | UTILITY stab |")
print("|---|---:|---:|---:|---:|---:|---:|---:|")
for s in schemes:
    st = [num(r[f"{s}_s"]) for r in att]
    fw = [num(r[f"{s}_f"]) for r in att]
    byrole = {r["role"]: num(r[f"{s}_s"]) for r in att}
    print(f"| {s} | {sum(st)/5:.3f} | {sum(fw)/5:.3f} | " +
          " | ".join(f"{byrole[ro]:.3f}" for ro in ["BOTTOM", "JUNGLE", "MIDDLE", "TOP", "UTILITY"]) + " |")

# ---------------------------------------------------------------------------------------------------------------------
# Charts (inline SVG in charts.html; screenshots by the Node script)
# ---------------------------------------------------------------------------------------------------------------------
COLORS = ["#2a78d6", "#eb6834", "#1baf7a", "#eda100", "#6250d6", "#52514e"]


def svg_bars(title, groups, series, data, lo=None, hi=None, width=780, height=330, ylabel=""):
    vals = [v for g in groups for (s, _) in series for v in [data.get(g, {}).get(s)] if v is not None]
    if not vals:
        return ""
    lo = min(min(vals), 0) if lo is None else lo
    hi = max(max(vals), 0) if hi is None else hi
    pad = (hi - lo) * 0.12 or 0.1
    lo -= pad if lo < 0 else 0
    hi += pad
    left, top, bottom, right = 60, 44, 56, 16
    pw, ph = width - left - right, height - top - bottom
    y = lambda v: top + ph * (hi - v) / (hi - lo)
    gw = pw / len(groups)
    bw = (gw - 14) / len(series)
    s = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" font-family="DejaVu Sans, sans-serif" font-size="12">',
         f'<rect width="{width}" height="{height}" fill="#fcfcfb"/>',
         f'<text x="{left}" y="22" fill="#0b0b0b" font-size="15" font-weight="600">{html.escape(title)}</text>']
    ticks = 6
    for i in range(ticks + 1):
        v = lo + (hi - lo) * i / ticks
        s.append(f'<line x1="{left}" x2="{width - right}" y1="{y(v):.1f}" y2="{y(v):.1f}" stroke="#e4e3df"/>'
                 f'<text x="{left - 6}" y="{y(v) + 4:.1f}" text-anchor="end" fill="#52514e">{v:.2f}</text>')
    s.append(f'<line x1="{left}" x2="{width - right}" y1="{y(0):.1f}" y2="{y(0):.1f}" stroke="#52514e"/>')
    for gi, g in enumerate(groups):
        x0 = left + gi * gw + 7
        for si, (name, color) in enumerate(series):
            v = data.get(g, {}).get(name)
            if v is None:
                continue
            x = x0 + si * bw
            y0, y1 = sorted((y(0), y(v)))
            s.append(f'<rect x="{x + 1:.1f}" y="{y0:.1f}" width="{bw - 2:.1f}" height="{max(y1 - y0, 1):.1f}" rx="2" fill="{color}">'
                     f'<title>{html.escape(g)} {html.escape(name)}: {v:+.3f}</title></rect>')
        s.append(f'<text x="{x0 + (gw - 14) / 2:.1f}" y="{top + ph + 17}" text-anchor="middle" fill="#0b0b0b">{g}</text>')
    lx = left
    for si, (name, color) in enumerate(series):
        s.append(f'<rect x="{lx}" y="{height - 24}" width="11" height="11" rx="2" fill="{color}"/>'
                 f'<text x="{lx + 15}" y="{height - 14}" fill="#52514e">{html.escape(name)}</text>')
        lx += 26 + len(name) * 7.2
    if ylabel:
        s.append(f'<text x="12" y="{top + ph / 2}" fill="#52514e" transform="rotate(-90 12 {top + ph / 2})" text-anchor="middle">{html.escape(ylabel)}</text>')
    s.append("</svg>")
    return "\n".join(s)


def svg_heatmap(title, row_labels, col_labels, matrix, vmin=-1.0, vmax=1.0, cell_w=112, row_h=34):
    left, top = 210, 56
    width = left + cell_w * len(col_labels) + 16
    height = top + row_h * len(row_labels) + 46
    s = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" font-family="DejaVu Sans, sans-serif" font-size="12">',
         f'<rect width="{width}" height="{height}" fill="#fcfcfb"/>',
         f'<text x="12" y="24" fill="#0b0b0b" font-size="15" font-weight="600">{html.escape(title)}</text>']
    for j, c in enumerate(col_labels):
        s.append(f'<text x="{left + j * cell_w + cell_w / 2:.1f}" y="44" text-anchor="middle" fill="#0b0b0b">{c}</text>')
    for i, lab in enumerate(row_labels):
        yv = top + i * row_h
        s.append(f'<text x="{left - 8}" y="{yv + row_h / 2 + 4:.1f}" text-anchor="end" fill="#52514e">{html.escape(lab)}</text>')
        for j, c in enumerate(col_labels):
            v = matrix.get((lab, c))
            xv = left + j * cell_w
            if v is None:
                fill, txt = "#f1f0ec", "n/a"
            else:
                t = max(-1.0, min(1.0, (v - 0) / max(abs(vmin), abs(vmax)) if vmin < 0 < vmax else (v - vmin) / (vmax - vmin)))
                if t >= 0:
                    r = round(252 + (42 - 252) * t)
                    g = round(252 + (120 - 252) * t)
                    b = round(251 + (214 - 251) * t)
                else:
                    tt = -t
                    r = round(252 + (235 - 252) * tt)
                    g = round(252 + (104 - 252) * tt)
                    b = round(251 + (52 - 251) * tt)
                fill = f"rgb({r},{g},{b})"
                txt = f"{v:+.2f}"
                text_fill = "#fcfcfb" if abs(t) > 0.62 else "#0b0b0b"
            s.append(f'<rect x="{xv}" y="{yv}" width="{cell_w - 2}" height="{row_h - 2}" rx="3" fill="{fill}"/>'
                     f'<text x="{xv + (cell_w - 2) / 2:.1f}" y="{yv + row_h / 2 + 4:.1f}" text-anchor="middle" fill="{text_fill if v is not None else "#52514e"}">{txt}</text>')
    s.append("</svg>")
    return "\n".join(s)


def svg_hbars(title, labels, values, notes, credited, width=860, unit="M pts"):
    left, top, row_h = 120, 46, 30
    width = width
    height = top + row_h * len(labels) + 36
    vmax = max(values) if values else 1
    s = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" font-family="DejaVu Sans, sans-serif" font-size="12">',
         f'<rect width="{width}" height="{height}" fill="#fcfcfb"/>',
         f'<text x="12" y="24" fill="#0b0b0b" font-size="15" font-weight="600">{html.escape(title)}</text>']
    barw = width - left - 250
    for i, (lab, v, note, cr) in enumerate(zip(labels, values, notes, credited)):
        yv = top + i * row_h
        s.append(f'<text x="{left - 8}" y="{yv + 19}" text-anchor="end" fill="#52514e">{html.escape(lab)}</text>')
        w = barw * v / vmax if vmax else 0
        col = "#2a78d6" if cr else "#eb6834"
        s.append(f'<rect x="{left}" y="{yv + 4}" width="{w:.1f}" height="{row_h - 10}" rx="3" fill="{col}"><title>{html.escape(lab)}: {v:.2f} {unit}</title></rect>'
                 f'<text x="{left + w + 8:.1f}" y="{yv + 19}" fill="#52514e">{v:.2f} {unit} ({html.escape(note)})</text>')
    s.append(f'<rect x="{left}" y="{height - 20}" width="11" height="11" rx="2" fill="#2a78d6"/><text x="{left + 15}" y="{height - 10}" fill="#52514e">credited today</text>'
             f'<rect x="{left + 130}" y="{height - 20}" width="11" height="11" rx="2" fill="#eb6834"/><text x="{left + 145}" y="{height - 10}" fill="#52514e">not credited</text>')
    s.append("</svg>")
    return "\n".join(s)


# Stability chart
stability_data = {}
for role in ROLES:
    t = ts[role]
    stability_data[role] = {"WPA/M A/B": num(t["r_wpa"]), "WR A/B": num(t["r_wr"])}
for role in ROLES:
    r = num(rel[("A", role)]["split_wpa"])
    rr = num(rel[("A", role)]["split_wr"])
    stability_data[role]["WPA/M demi-fenêtres (SB)"] = 2 * r / (1 + r) if r is not None else None
    stability_data[role]["WR demi-fenêtres (SB)"] = 2 * rr / (1 + rr) if rr is not None else None
chart_stability = svg_bars(
    "Stabilité d'une fenêtre à l'autre : WPA par minute contre winrate (r de Pearson)",
    ROLES, [("WPA/M A/B", COLORS[0]), ("WR A/B", COLORS[1]),
            ("WPA/M demi-fenêtres (SB)", COLORS[2]), ("WR demi-fenêtres (SB)", COLORS[3])],
    stability_data, lo=0, hi=0.65, height=350)

# Teammates chart
mate_data = {}
for role in ROLES:
    t = tc[role]
    mate_data[role] = {
        "WPA même partie": num(t["r_wpa_mate_same"]),
        "WR même partie": num(t["r_win_mate_same"]),
        "WPA autres parties": num(t["r_wpa_mate_loo"]),
        "WR autres parties": num(t["r_win_mate_loo"]),
    }
chart_mate = svg_bars(
    "Couplage aux coéquipiers : le WPA/M n'est pas le winrate",
    ROLES, [("WPA même partie", COLORS[0]), ("WR même partie", COLORS[1]),
            ("WPA autres parties", COLORS[2]), ("WR autres parties", COLORS[3])],
    mate_data, lo=-0.05, hi=0.78, height=350)

# Events chart
ev_sorted = sorted(evk, key=lambda r: -num(r["sum_abs_M"]))
chart_events = svg_hbars(
    "Valeur absolue du WPA par type d'événement", [r["kind"] for r in ev_sorted],
    [num(r["sum_abs_M"]) for r in ev_sorted], [f"{num(r['mean_pts']):+.2f} pts/event" for r in ev_sorted],
    [r["credited"] == "true" for r in ev_sorted])

# Misses heatmap
miss_matrix = {}
for m in miss_metrics:
    for role in ROLES:
        r = mw.get((role, m))
        if r:
            miss_matrix[(m, role)] = num(r["r_wpa"])
chart_miss = svg_heatmap(
    "Même partie : corrélation entre WPA/M et les autres métriques",
    miss_metrics, ROLES, miss_matrix, vmin=-1.0, vmax=1.0)

# Future heatmap
future_matrix = {}
for m in future_metrics:
    for role in ROLES:
        v = ms.get((role, m))
        if v:
            future_matrix[(m, role)] = v["r_wpa"]
chart_future = svg_heatmap(
    "Prédire le WPA/M futur : percentile fenêtre A contre WPA/M fenêtre B",
    future_metrics, ROLES, future_matrix, vmin=-0.2, vmax=0.6)

# Ratings charts
def ratings_data(target_field):
    data = {}
    for role in ROLES:
        pl = [d for d in half1 if d["role"] == role]
        data[role] = {rat: corr([d.get(rat) for d in pl], [d[target_field] for d in pl])[0] for rat in RATINGS}
    return data


chart_rwpa = svg_bars(
    "Notes (fenêtre A) contre WPA/M futur (fenêtre B, moitié 1)",
    ROLES, [(r, COLORS[i]) for i, r in enumerate(RATINGS)], ratings_data("wpa_b"), lo=0, hi=0.6, height=340)
chart_rwr = svg_bars(
    "Notes (fenêtre A) contre winrate futur (fenêtre B, moitié 1)",
    ROLES, [(r, COLORS[i]) for i, r in enumerate(RATINGS)], ratings_data("wr_b"), lo=-0.03, hi=0.28, height=340)

sections = [
    ("chart-stability", "ratings-impact-stability.png", chart_stability),
    ("chart-teammates", "ratings-impact-teammates.png", chart_mate),
    ("chart-events", "ratings-impact-events.png", chart_events),
    ("chart-misses", "ratings-impact-misses.png", chart_miss),
    ("chart-future", "ratings-impact-future.png", chart_future),
    ("chart-ratings-wpa", "ratings-impact-ratings-wpa.png", chart_rwpa),
    ("chart-ratings-wr", "ratings-impact-ratings-wr.png", chart_rwr),
]
body = []
for sid, fname, svg in sections:
    body.append(f'<section class="chart" id="{sid}" data-file="{fname}">{svg}</section>')
doc = """<!doctype html><html><head><meta charset="utf-8"><style>
body{margin:0;padding:16px;background:#f4f3ef;font-family:DejaVu Sans,sans-serif}
.chart{display:inline-block;margin:8px;background:#fcfcfb;padding:8px;border-radius:6px}
section#chart-ratings svg{display:block;margin-bottom:8px}
</style></head><body>""" + "".join(body) + "</body></html>"
with open(f"{out}/charts.html", "w") as f:
    f.write(doc)
print(f"\nWrote {out}/charts.html ({len(sections)} charts) -> PNGs in {img}")
