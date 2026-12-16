# Do ratings predict anything?

Short answer: **yes, but modestly**. On 98,558 games from the collection (Diamond+ EUW, 12/13–12/15), the `overall` rating computed on earlier games predicts the **following** win rate with a correlation of **+0.187** (95% CI `[+0.15, +0.22]`, n = 3,284 players) against **+0.037** `[+0.00, +0.07]` for past win rate alone. The relationship remains **+0.188** after controlling for past win rate (partial correlation). It also weakly predicts LP gained afterwards: **+0.055** `[+0.01, +0.10]` (against **−0.089** for current LP alone, and **+0.092** for season win rate). The signal is real but weak, and the current weights leave aside a few useful metrics while giving weight to metrics that mostly follow winning rather than predicting it.

## Data and method

- **Dataset**: first 1,000 lots of `data/riot` (a Diamond+ collection, EUW) hard-linked into a working directory, computed with `pinkward transform`; `BASE` (the script's environment variable for a flat-tables directory; a performance set of 14,816 games was used for the first attempt) was used, but its `riot_league` history (9 h) does not allow the LP design and its per-role counts are too small (~100 judged players). The final set contains **98,558 games**, **985,580 player-game rows**, **51,007 players** and **58 oriented match-grain metrics** (out of 76 in the catalog). `riot_league` is taken whole from the collection, read-only: 172,646 players, from 12/13 18:46 to 12/15 01:22 (30.4 h).
- **Time split**: `time` design: rating on games with `game_start < 2026-12-01` (61,504 games), target on games `>= 2026-12-01` (37,054 games), in the same role, with at least 10 games before and 10 after. Percentiles are **recomputed window by window** (reference: players of the role with at least 10 values in the window; rank = share strictly below + half of the ties), and the rating applies the engine's formula (renormalised weighted mean, coverage ≥ 0.5, shrinkage `k = 5` towards 50). Nothing from the target window enters the rating.
- **LP design**: for each player, `t0` is the date of their first `riot_league` capture in the window (ranked solo Q ladder filtered); the rating uses games before this `t0`, the target is the change between the first and the last capture when they are at least 12 h apart: `d_lp = ladder(last) - ladder(first)` (continuous scale across divisions), `d_games`, `d_wr`. The argmax of `d_lp` never uses a game after `t0`. Players are split into two halves by `hash(player_id) % 2`: **all train/judge splits are made on half 1**, never on the same players used to choose the weights. For deriving automatic weights, half 0 is split again in two (`hash % 4`) and a metric is kept only if it is positive in both folds.
- **Metrics**: Pearson correlation between the metric's percentile in window A and (i) future win rate in B (`r future WR`), (ii) win rate of the same window A (`r same window`), and stability = correlation between the percentiles of A and B for the same metric and the same role (players with ≥ 10 values in both windows). 95% CIs are given by Fisher transformation; the "ceiling" is an estimate of binomial noise (observed variance − mean binomial variance), capped at 0, hence coarse for roles with small counts.
- **Verification**: on all games, the rating recomputed by the script matches the engine's `player_rating` at `r = 0.999998–0.999999` with a maximum difference of 0.09 (rounded to 0.1 in the engine). See `scripts/ratings-validation.sql` and `scripts/ratings-validation.py`.

Reproducible command (from the repository):

```bash
cargo build --release
env WORK="$PWD/validation-work" LOTS=1000 KEEP=1 scripts/ratings-validation.sh
```

(The script hard-links the read-only collection (`COLLECT`, default `data`), computes the base in its working
directory `WORK` if it does not exist, writes the CSVs to `OUT` (default `$WORK/out`) and the SVGs to `IMG` (default
`docs/img`). `BASE` (a flat-tables directory such as a performance set) takes a set whole instead of the first `LOTS`
lots; `LEAGUE` (default `$WORK/data/riot/riot_league`) points to the ranked snapshots used for the LP target;
`COLLECT` points to the collection's data directory; `LOTS`, `SPLIT`, `KEEP`, `MEMORY` and `PINKWARD_BIN` are the
script's other environment variables, described at the top of `scripts/ratings-validation.sh`.)

## 1. Does the rating predict future win rate?

Half 1 of the players, same roles, ≥ 10 games before and after the split.

| role | players | ceiling | past WR (role) | past WR (all roles) | `overall` | `laning` | `pred` | `pred_stab` | `overall` net of past WR |
|---|---:|---:|---|---|---|---|---|---|---:|
| TOP | 582 | 0.36 | +0.008 [-0.07, +0.09] | −0.003 [-0.08, +0.08] | **+0.165** [+0.08, +0.24] | +0.157 [+0.08, +0.24] | +0.137 [+0.06, +0.22] | +0.134 [+0.05, +0.21] | +0.174 |
| JUNGLE | 651 | 0.43 | +0.039 [-0.04, +0.12] | +0.048 [-0.03, +0.12] | **+0.190** [+0.12, +0.26] | +0.109 [+0.03, +0.18] | +0.175 [+0.10, +0.25] | +0.165 [+0.09, +0.24] | +0.191 |
| MIDDLE | 683 | 0.40 | +0.052 [-0.02, +0.13] | +0.077 [+0.00, +0.15] | **+0.246** [+0.17, +0.32] | +0.206 [+0.13, +0.28] | +0.195 [+0.12, +0.27] | +0.187 [+0.11, +0.26] | +0.247 |
| BOTTOM | 711 | 0.00* | +0.063 [-0.01, +0.14] | +0.059 [-0.01, +0.13] | **+0.162** [+0.09, +0.23] | +0.121 [+0.05, +0.19] | +0.151 [+0.08, +0.22] | +0.152 [+0.08, +0.22] | +0.151 |
| UTILITY | 657 | 0.00* | +0.015 [-0.06, +0.09] | −0.014 [-0.09, +0.06] | **+0.161** [+0.09, +0.23] | +0.133 [+0.06, +0.21] | +0.093 [+0.02, +0.17] | +0.071 [-0.01, +0.15] | +0.164 |
| **all roles** | **3,284** | 0.30 | +0.037 [+0.00, +0.07] | +0.035 [+0.00, +0.07] | **+0.187** [+0.15, +0.22] | +0.146 [+0.11, +0.18] | +0.154 [+0.12, +0.19] | +0.146 [+0.11, +0.18] | **+0.188** |

\* Estimated ceiling negative, capped at 0: the binomial-noise estimator is too coarse at these counts; the correlation estimates and their CIs remain significant.

![Correlation with win rate after the split](img/ratings-validation-time.svg)

Takeaways:

- **`overall` clearly beats past win rate** in all five roles (except UTILITY where `overall` stays at +0.161 against +0.015, but `pred/pred_stab` are lower). Past win rate over an 18-day window predicts almost nothing of the next 12 days; the rating, which aggregates in-game metrics, slightly more.
- **`laning` is almost as predictive** as `overall` for TOP and MIDDLE, but less for JUNGLE and BOTTOM. The two ratings are very redundant by construction (shared lane metrics).
- **`pred` and `pred_stab`** (weights derived only on half 0, see § 3) approach `overall` but never beat it overall; they improve JUNGLE and BOTTOM, and remain behind in MIDDLE and especially UTILITY. Their gain is not magic: they only replace hand-chosen weights with weights estimated on a single half, with sampling noise.
- The **control for past win rate** (`overall` net) stays around +0.15 to +0.25 per role: the rating is not just past win rate in disguise.
- The ceilings estimate that with windows of ~10–30 games per player, binomial noise mechanically caps correlations around 0.3–0.4; the observed +0.19 is not negligible relative to this limit.

## 2. Does the rating predict LP gained?

LP design, half 1, main role, ≥ 3 ranked games between the two captures (≥ 12 h apart).

**LP gained (`d_lp`), 1,903 players**

| role | players | current LP alone (`ladder0`) | season WR (`season_wr`) | window WR (`wr_a`) | `overall` | `laning` | `pred` | `pred_stab` |
|---|---:|---|---|---|---|---|---|---|
| TOP | 277 | −0.127 [-0.24, −0.01] | +0.062 [-0.06, +0.18] | +0.036 [-0.08, +0.15] | +0.117 [-0.00, +0.23] | +0.105 [-0.01, +0.22] | +0.109 [-0.01, +0.22] | +0.113 [-0.00, +0.23] |
| JUNGLE | 365 | −0.085 [-0.19, +0.02] | +0.124 [+0.02, +0.22] | +0.021 [-0.08, +0.12] | +0.041 [-0.06, +0.14] | +0.064 [-0.04, +0.17] | +0.092 [-0.01, +0.19] | +0.094 [-0.01, +0.20] |
| MIDDLE | 477 | −0.107 [-0.19, −0.02] | +0.173 [+0.08, +0.26] | +0.033 [-0.06, +0.12] | +0.030 [-0.06, +0.12] | +0.048 [-0.04, +0.14] | +0.050 [-0.04, +0.14] | +0.047 [-0.04, +0.14] |
| BOTTOM | 430 | −0.046 [-0.14, +0.05] | −0.020 [-0.11, +0.07] | −0.089 [-0.18, +0.01] | +0.090 [-0.00, +0.18] | +0.109 [+0.01, +0.20] | +0.089 [-0.01, +0.18] | +0.093 [-0.00, +0.19] |
| UTILITY | 354 | −0.105 [-0.21, −0.00] | +0.094 [-0.01, +0.20] | −0.044 [-0.15, +0.06] | +0.004 [-0.10, +0.11] | −0.017 [-0.12, +0.09] | +0.028 [-0.08, +0.13] | +0.058 [-0.05, +0.16] |
| **all** | **1,903** | **−0.089** [-0.13, −0.04] | **+0.092** [+0.05, +0.14] | −0.009 [-0.05, +0.04] | **+0.055** [+0.01, +0.10] | **+0.065** [+0.02, +0.11] | **+0.071** [+0.03, +0.12] | **+0.077** [+0.03, +0.12] |

- **Current LP alone predicts the opposite** of what we want to predict (`−0.089`): this is regression to the mean over 30 h, a player high up can hardly climb further. It is not a useful predictor of progress.
- The most solid figure for the ratings is **LP per game** (`+0.048` for `overall`, `+0.066` for `pred_stab`) and **LP gained** (`+0.055` to `+0.077`), of the same order as **season win rate** (`+0.092`, which contains more history and is not aligned with the 18-day window). Window win rate `wr_a` alone predicts almost nothing (`−0.009`).
- Per role, the LP signal is mostly carried by **TOP and BOTTOM** (`+0.09` to `+0.11`), weaker in MIDDLE (`+0.03` to `+0.05`), UTILITY (`+0.00` to `+0.06`) and JUNGLE. **Future win rate ≥ 10 games** (504 players in total, 80–128 per role): `overall` +0.017 `[-0.07, +0.10]`, `laning` +0.060 `[-0.03, +0.15]`, `pred_stab` +0.079 `[-0.01, +0.16]`, `ladder0` −0.079 `[-0.17, +0.01]`; the CIs are too wide per role to decide.
- **Limitation**: the LP target is estimated over ~30 h (a few captures per player); the coefficients for each role are therefore noisy, and `pred`/`pred_stab` were chosen on half 0 (selection bias controlled by half 1). The weakness of the LP signal does not mean the rating is worthless: future win rate and LP are two different targets, and the rating is a mean of percentiles, not an LP-gain model.

## 3. Metrics: predictive power, stability, and traps

Figures on both halves (the correlations in the "future" column are therefore computed on ~1,200–1,450 players per role, end-of-phase metrics on ~650–820). The full per-role table is in `metric_stats.csv`; the following figure places each metric and each role.

![Stability and correlation with future win rate](img/ratings-validation-metrics.svg)

### What predicts and repeats

- **Lane leads at 15 min** (`gold_diff_15`, `lane_xp_diff_15`, `lane_cs_diff_15`): `r future` +0.11 to +0.17, stability 0.34–0.65 depending on the role. Good trade-off and present in `overall` (TOP/MIDDLE) and `laning`.
- **Damage per minute and damage share** (`fight_damage_per_min*`, `fight_damage_share`, `fight_damage_per_gold`): `r future` +0.11 to +0.17, stability 0.55–0.71; this is the core of the BOTTOM and JUNGLE roles, and a metric to strengthen in MIDDLE/TOP.
- **Kill participation** (`kill_participation`, `fight_kp_early/mid`): +0.11 to +0.17, stability 0.3–0.5. Very good in JUNGLE/UTILITY, useful in TOP/MIDDLE.
- **Added win probability** (`wp_wpa_per_min`): +0.10 to +0.14, stability 0.44–0.54; solid but less correlated than lane leads in TOP/MIDDLE. It remains a good aggregate and already weighs 3 in the files.
- **Survival** (`surv_deaths`, `surv_deaths_per_min_*`, `surv_life_length`): modest correlations (+0.02 to +0.08 depending on role) but high stability (0.6–0.7); the low weight is justified, except perhaps in UTILITY where `surv_deaths` (+0.062) and `surv_life_length` (+0.062) are worth more than its current weight 0.5.
- **Vision** (`vis_wards_per_min`, `vis_control_wards`, `vis_wards_killed_per_min`): **very stable** (0.77–0.93) but **barely predictive** (+0.01 to +0.07; in UTILITY +0.04 to +0.085, highest for `vis_wards_per_min_late`). It describes the role, not future win-rate gain.

### What follows winning without predicting it (trap)

These metrics have a strong correlation **with same-window win rate** and almost zero stability, which is the sign that they are a **consequence** of the win or of the team score rather than an individual skill:

| metric (role) | same-window r | future r | stability |
|---|---:|---:|---:|
| `fight_teamfight_win_rate` (all roles) | +0.60 to +0.66 | +0.016 to +0.071 | 0.05–0.09 |
| `obj_team_barons`, `obj_first_baron` | +0.40 to +0.56 | −0.02 to +0.04 | 0.01–0.13 |
| `obj_team_dragons` | +0.40 to +0.55 | −0.03 to +0.06 | 0.03–0.31 |
| `obj_presence` (JUNGLE: current weight 2) | +0.02 | +0.039 | 0.18 |
| `obj_dragon_presence` (JUNGLE: current weight 1) | −0.01 | +0.013 | 0.17 |

`fight_teamfight_win_rate` is present in the current `overall` with weight 1 in all roles (shared weight): it is the most questionable weight. `obj_turret_damage_per_min` (weight 1 in TOP, future r +0.021, stability 0.70) and `surv_deaths` in BOTTOM (+0.024) are also weak.

### Table of metrics currently weighted in `overall`

| role | metric | weight | future WR r | stability | same-window r |
|---|---|---:|---|---:|---:|
| TOP | `gold_diff_15` | 2 | +0.156 [+0.10, +0.21] | 0.52 | +0.24 |
| TOP | `lane_cs_diff_15` | 1 | +0.145 [+0.09, +0.20] | 0.65 | +0.15 |
| TOP | `lane_xp_diff_15` | 1 | +0.145 [+0.09, +0.20] | 0.47 | +0.25 |
| TOP | `wp_wpa_per_min` | 3 | +0.123 [+0.07, +0.18] | 0.44 | +0.36 |
| TOP | `fight_damage_per_min` | 1 | +0.120 [+0.06, +0.18] | 0.67 | +0.18 |
| TOP | `kill_participation` | 1.5 | +0.109 [+0.05, +0.16] | 0.41 | +0.15 |
| TOP | `surv_deaths` | 1 | +0.068 [+0.01, +0.12] | 0.67 | +0.27 |
| TOP | `fight_teamfight_win_rate` | 1 | +0.059 [+0.00, +0.12] | 0.09 | +0.60 |
| TOP | `obj_turret_damage_per_min` | 1 | +0.021 [-0.04, +0.08] | 0.70 | +0.22 |
| JUNGLE | `kill_participation` | 1 | +0.165 [+0.11, +0.22] | 0.49 | +0.09 |
| JUNGLE | `wp_wpa_per_min` | 3 | +0.144 [+0.09, +0.20] | 0.46 | +0.39 |
| JUNGLE | `fight_kp_early` | 1 | +0.132 [+0.08, +0.19] | 0.44 | +0.03 |
| JUNGLE | `gold_diff_15` | 2 | +0.112 [+0.06, +0.17] | 0.46 | +0.26 |
| JUNGLE | `lane_ka_diff_15` | 1 | +0.105 [+0.05, +0.16] | 0.34 | +0.32 |
| JUNGLE | `fight_teamfight_win_rate` | 1 | +0.045 [-0.01, +0.10] | 0.07 | +0.65 |
| JUNGLE | `obj_presence` | 2 | +0.039 [-0.02, +0.09] | 0.18 | +0.02 |
| JUNGLE | `surv_deaths` | 1 | +0.034 [-0.02, +0.09] | 0.60 | +0.31 |
| JUNGLE | `obj_dragon_presence` | 1 | +0.013 [-0.04, +0.07] | 0.17 | −0.01 |
| MIDDLE | `lane_xp_diff_15` | 1 | +0.169 [+0.12, +0.22] | 0.44 | +0.31 |
| MIDDLE | `gold_diff_15` | 2 | +0.155 [+0.10, +0.21] | 0.47 | +0.30 |
| MIDDLE | `lane_cs_diff_15` | 1 | +0.152 [+0.10, +0.20] | 0.68 | +0.17 |
| MIDDLE | `fight_damage_per_min` | 1.5 | +0.143 [+0.09, +0.19] | 0.64 | +0.23 |
| MIDDLE | `wp_wpa_per_min` | 3 | +0.130 [+0.08, +0.18] | 0.50 | +0.38 |
| MIDDLE | `kill_participation` | 2 | +0.117 [+0.06, +0.17] | 0.49 | +0.16 |
| MIDDLE | `surv_deaths` | 1 | +0.071 [+0.02, +0.12] | 0.70 | +0.23 |
| MIDDLE | `fight_teamfight_win_rate` | 1 | +0.016 [-0.04, +0.07] | 0.07 | +0.66 |
| BOTTOM | `fight_damage_share` | 1 | +0.150 [+0.10, +0.20] | 0.62 | +0.20 |
| BOTTOM | `fight_damage_per_min` | 2 | +0.137 [+0.09, +0.19] | 0.56 | +0.30 |
| BOTTOM | `gold_diff_15` | 2 | +0.119 [+0.07, +0.17] | 0.34 | +0.37 |
| BOTTOM | `lane_cs_diff_15` | 1 | +0.109 [+0.06, +0.16] | 0.50 | +0.24 |
| BOTTOM | `kill_participation` | 1.5 | +0.108 [+0.06, +0.16] | 0.38 | +0.21 |
| BOTTOM | `wp_wpa_per_min` | 3 | +0.106 [+0.05, +0.16] | 0.48 | +0.39 |
| BOTTOM | `fight_teamfight_win_rate` | 1 | +0.045 [-0.01, +0.10] | 0.05 | +0.65 |
| BOTTOM | `fight_teamfight_survival` | 1 | +0.039 [-0.01, +0.09] | 0.39 | +0.38 |
| BOTTOM | `surv_deaths` | 1 | +0.024 [-0.03, +0.08] | 0.67 | +0.22 |
| UTILITY | `kill_participation` | 3 | +0.123 [+0.07, +0.18] | 0.48 | +0.12 |
| UTILITY | `wp_wpa_per_min` | 3 | +0.106 [+0.05, +0.16] | 0.54 | +0.32 |
| UTILITY | `vis_wards_per_min` | 2 | +0.063 [+0.01, +0.12] | 0.89 | +0.02 |
| UTILITY | `vis_control_wards` | 1 | +0.041 [-0.01, +0.09] | 0.91 | +0.02 |
| UTILITY | `vis_wards_killed_per_min` | 1 | +0.071 [+0.02, +0.12] | 0.77 | +0.07 |
| UTILITY | `fight_teamfight_win_rate` | 1 | +0.071 [+0.02, +0.12] | 0.09 | +0.66 |
| UTILITY | `surv_deaths` | 0.5 | +0.062 [+0.01, +0.12] | 0.71 | +0.20 |

Strong metrics currently absent: `fight_damage_per_min_late` (+0.169) and `fight_damage_per_min_mid` (+0.162) in BOTTOM; `lane_ka_diff_15` (+0.126) and `fight_teamfight_survival` (+0.114) in UTILITY; `fight_damage_share` (+0.175) and `fight_damage_per_min_mid` (+0.157) in MIDDLE.

## 4. Proposed weights (without applying them)

### Automatic rule tested

In the script, a metric enters an automatic scheme only if, on **half 0**, (i) its pooled `r future` exceeds `2.6 / sqrt(n)`, (ii) it is positive in both folds of that half, and (iii) its stability is positive in both folds. Weights then equal `r future` (scheme `pred`) or `r future × stability` (scheme `pred_stab`), scaled so that the maximum is 3.

Result on half 0 (per-role detail in `weights.csv`):

Obtained `pred_stab` weights (the `pred` weights differ only by the missing stability factor and are in `weights.csv`):

- **TOP**: `lane_cs_15` 3, `gold_diff_15` 2.81, `fight_damage_per_min_late` 2.75, `lane_cs_diff_15` 2.70, `cs_per_min_10` 2.63, `lane_cs_5` 2.54, `lane_xp_diff_15` 2.32, `fight_damage_per_min_mid` 2.30, `lane_level6_time` 1.58, `wp_wpa_per_min` 1.42, `lane_ka_diff_15` 1.29, `obj_deaths_before_obj` 1.23, `obj_first_baron` 0.86. `fight_teamfight_win_rate` is excluded.
- **JUNGLE**: `fight_damage_share` 3, `fight_damage_per_min` 2.98, `fight_damage_per_min_early` 2.55, `fight_damage_per_gold` 2.49, `kill_participation` 1.89, `gold_diff_15` 1.62, `fight_kp_early` 1.60, `lane_xp_diff_15` 1.48, `wp_wpa_per_min` 1.29, `lane_ka_diff_15` 1.16, `fight_kp_mid` 1.15. Objective metrics disappear.
- **MIDDLE**: `lane_cs_diff_15` 3, `lane_cs_15` 2.68, `lane_xp_diff_15` 1.97, `gold_diff_15` 1.90. Proposal too narrow: `fight_damage_share` (+0.175) and `fight_damage_per_min` (+0.130) are discarded by the threshold on half 0 even though they are among the best overall.
- **BOTTOM**: `fight_damage_per_min_early` 3, `fight_damage_per_min_mid` 2.96, `fight_damage_share` 2.55, `vis_team_ward_share` 2.38, `fight_damage_per_min` 2.32, `fight_damage_per_gold` 2.09, `prof_first_legendary` 2.08, `cs_per_min_10` 2.04, `fight_damage_per_min_late` 1.91, `kill_participation` 1.21, `gold_diff_15` 1.20, `fight_kp_mid` 1.07, `fight_kp_early` 0.99. `fight_teamfight_win_rate`, `surv_deaths` and `fight_teamfight_survival` disappear.
- **UTILITY**: `prof_first_legendary` 3, `fight_teamfight_survival` 2.78, `kill_participation` 2.18, `lane_ka_diff_15` 0.76, `fight_teamfight_win_rate` 0.47. The rule discards almost all vision (barely predictive), but it keeps `fight_teamfight_win_rate` (unstable) and misses `vis_wards_per_min_late` (+0.085, very stable); hence its disappointing performance (+0.071 against +0.161 for `overall`).

**Assessment of the automatic rule**: sound principle (predictive power × stability, per role, out-of-sample selection), but **thresholds too hard and half-0 variance**: it finds the main useful families (lane in TOP/MIDDLE, damage in JUNGLE/BOTTOM) but loses solid metrics in MIDDLE/UTILITY and its performance judged on half 1 stays below `overall`. To be used as a safety net or to suggest, not as a raw replacement.

### Reasoned proposal (to be decided)

I would propose to **keep the structure of `overall`** and make targeted changes, justified by future correlations and stability:

- **Remove or strongly lower** `fight_teamfight_win_rate` (weight 1 everywhere; future r ≤ 0.071, stability 0.05–0.09, strong correlation with same-window win rate → consequence of winning), `obj_presence` (weight 2 in JUNGLE) and `obj_dragon_presence` (weight 1 in JUNGLE), `obj_turret_damage_per_min` in TOP, `surv_deaths` in BOTTOM; keep `fight_kp_early` in JUNGLE (r +0.132) rather than objectives; leave `surv_deaths` at 0.5 in UTILITY or raise it slightly to 1.
- **Increase / add** in each role the metrics that are both predictive and stable:
  - TOP: `gold_diff_15` 3, `lane_cs_diff_15` 2.5, `lane_xp_diff_15` 2.5, `fight_damage_per_min_mid` 2, `fight_damage_per_min_late` 2, `fight_damage_per_min` 2, `fight_damage_share` 1.5, `wp_wpa_per_min` 2, `kill_participation` 1.5, `lane_ka_diff_15` 1.5, `surv_deaths` 1.
  - JUNGLE: `kill_participation` 3, `fight_damage_per_min` 2.5, `fight_damage_share` 2.5, `fight_damage_per_min_early` 2, `fight_kp_early` 2, `wp_wpa_per_min` 2.5, `gold_diff_15` 2, `lane_ka_diff_15` 1.5, `lane_xp_diff_15` 1.5, `surv_deaths` 1.
  - MIDDLE: `lane_xp_diff_15` 3, `lane_cs_diff_15` 3, `gold_diff_15` 2.5, `fight_damage_share` 2.5, `fight_damage_per_min` 2, `fight_damage_per_min_mid` 2, `wp_wpa_per_min` 2.5, `kill_participation` 2, `surv_deaths` 1.
  - BOTTOM: `fight_damage_per_min_late` 3, `fight_damage_per_min_mid` 3, `fight_damage_per_min` 2.5, `fight_damage_share` 2.5, `fight_damage_per_min_early` 2, `gold_diff_15` 2, `wp_wpa_per_min` 2.5, `kill_participation` 1.5, `lane_cs_diff_15` 1.5, `prof_first_legendary` 1.5.
  - UTILITY: `kill_participation` 3, `lane_ka_diff_15` 2.5, `fight_teamfight_survival` 2.5, `wp_wpa_per_min` 2.5, `fight_kp_early` 2, `lane_xp_diff_15` 1.5, `vis_wards_per_min` 1.5, `vis_wards_per_min_late` 1.5, `vis_control_wards` 1, `vis_wards_killed_per_min` 1, `surv_deaths` 1.
- These weights are orders of magnitude, not a fine fit: the CIs of metric correlations are ±0.05–0.08 per role, and the rating is a mean of percentiles (redundancies between lane or damage metrics are strong). A clean automatic tuning would require cross-validation over several windows and a redundancy penalty; it is not necessary for V1 if we simply remove obviously dead weights and strengthen the best ones.

### Effect on top players

On all games (players with ≥ 20 games in their main role), `pred_stab` moderately changes the ranking of `overall`; the table gives the rank correlation, the overlap of the top 20 and the average LP/win rate of both tops:

| role | players | overall/pred_stab rank corr. | common top 20 | overall top 20: LP, WR | pred_stab top 20: LP, WR |
|---|---:|---:|---:|---|---|
| TOP | 1,593 | 0.84 | 8 | 1,297 LP, 65.6% | 1,587 LP, 61.3% |
| JUNGLE | 2,058 | 0.54 | 3 | 1,249 LP, 63.2% | 1,041 LP, 61.4% |
| MIDDLE | 2,031 | 0.69 | 4 | 1,555 LP, 66.1% | 1,607 LP, 59.8% |
| BOTTOM | 2,029 | 0.69 | 11 | 1,266 LP, 71.3% | 1,369 LP, 64.0% |
| UTILITY | 2,094 | 0.65 | 4 | 1,423 LP, 58.4% | 1,289 LP, 60.4% |

- The **top 20 changes strongly** (3 to 11 players in common): the measured weights favour lane/damage specialists and move players with high LP/WR who were carried by stable but barely predictive metrics (vision, objectives, survival) or by `fight_teamfight_win_rate`.
- Examples: in TOP, `ARGIE Camille#SB6` (74%, 2,303 LP) is 1st with `overall` and 10th with `pred_stab`, while `G4KG05#0023` (66%, 2,265 LP) goes 4th → 1st and `SCHIZO POSTER#redit` (64%, 791 LP) 9th → 2nd. In MIDDLE, `Monkey D Dyenn#SB6` (70%, 1,363 LP) stays 1st; `yüzenköfte#EUW` (68%, 2,561 LP) enters the top 3 of `pred_stab` while it is not in the top 10 of `overall`. In BOTTOM, `Upset#1006` (74%, 2,358 LP) moves from 7th to 1st. In UTILITY, `Rekkles#1996` (63%, 1,788 LP) stays 1st; the `pred_stab` top 20 has a lower average LP than that of `overall` (1,289 against 1,423 LP) for a similar average win rate.
- **Consequence**: the measured scheme is not "better" for a prestige ranking (it trades current LP/WR for future win-rate prediction); this is consistent with its target. The retained proposal should therefore stay close to `overall`, fixing the dead weights, rather than adopting `pred_stab` as is.

## Files and reproducibility

- `scripts/ratings-validation.sh`: prepares the base (hard links, transform), runs the SQL and the Python summary.
- `scripts/ratings-validation.sql`: `time` / `lp` / `all` designs, metrics, automatic weights, engine check, tops.
- `scripts/ratings-validation.py`: report tables (standard output) and SVG charts.
- `docs/img/ratings-validation-time.svg`, `docs/img/ratings-validation-metrics.svg`.
- No change to `ratings/*.toml` or to the Rust code; no commit.

### Doubts and what remains

- The 100,000-game set comes from the **first lots** of the collection (start of the crawl, 30-day histories): players read at the end of the window may have a truncated history, which probably slightly dampens the correlations and stability. A validation on a random sample of lots or on the full collection (`COLLECT`, `data` by default), a pass taking several minutes/hours and not done here, would confirm the figures.
- The **LP target** covers only ~30 h of captures, with players of different ranks and few games; the LP signal (`+0.06` to `+0.08`) remains to be confirmed over several days. The fact that `ladder0` negatively predicts the LP change is mechanical (regression to the mean) and should not be read as "being high makes you lose LP".
- `pred`/`pred_stab` are derived on a single half: the metrics kept near the threshold (especially MIDDLE and UTILITY) are unstable. An automatic scheme in production should be regularised (ridge regression on percentiles or a redundancy penalty) and re-evaluated on several splits.
- Correlations are descriptive: a metric such as `wp_wpa_per_min` or damage is partly computed from the same game as the window win rate; the time design avoids leakage into the next window, but does not prove causality (improving damage does not guarantee winning).
