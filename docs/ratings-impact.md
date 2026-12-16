# An impact rating: WPA as target, what it is worth and what it misses

Short answer: **WPA per minute is a much better individual target than win rate**. Across 98,558 games from the collection (Diamond+ EUW), its correlation from one 12-day window to the next is **+0.46 to +0.53** depending on the role (split-half reliability 0.45–0.56), against **+0.04 to +0.08** for win rate (0.04–0.12). It is **independent of teammate quality**: its correlation with teammate quality computed on their *other* games ranges from −0.005 to +0.004 (within player: −0.009 to −0.018), while win rate correlates +0.043 to +0.053 with the same quality; between the lowest and highest teammate quartile, win rate goes from 46–47% to 52–53% while WPA stays flat. It mainly captures laning, fights and survival, **and captures vision and objectives very poorly** (correlations ≈ 0), and **its current attribution cannot be clearly improved**: every measured variant (crediting objectives, towers, plates, other killer/assistant/victim splits) lowers stability or prediction. Finally, the `overall` rating predicts future WPA (+0.33 to +0.47 per role) but **less well than past WPA itself** (+0.46 to +0.53), and adds almost nothing beyond it (partial correlation ≈ 0). Weights derived on future impact (survival, lane, participation; vision and objectives nearly absent) beat `overall` on future WPA in all roles (+0.44 to +0.55, 0.44 in JUNGLE) but lose win rate, especially in BOTTOM: the two targets diverge.

## Data and method

- **Dataset**: first 1,000 lots of `data/riot` (a Diamond+ collection, EUW) hard-linked, computed with `pinkward transform`: **99,978 games** (1,420 remakes), **98,558 retained games**, **985,580 player-game rows**, **51,007 players**, **79 metrics** including 58 oriented at game grain. Games from 11/13 19:00 to 12/13 21:58.
- **Time split**: window A `game_start < 2026-12-05`, window B after, same role, at least 10 games in each: **5,221 player-role pairs** judged (900 to 1,135 per role). Percentiles for each metric are **recomputed window by window** (reference: players of the role with ≥ 10 values in the window; rank = share strictly below + half of the ties). Nothing from window B enters a rating of window A.
- **Targets**: (i) win rate of window B, (ii) **future WPA per minute** (mean `wp_wpa_per_min` in B, same role). For all-role correlations, WPA is standardised by role (role mean/std); per role, Pearson on raw means is enough.
- **Samples**: half 0 (`hash(player_id) % 2 == 0`, split again into two folds `% 4`) to derive weights and control overfitting; half 1 to judge. Current ratings (`overall`, `laning`) are recomputed by the script with the same formula as the engine (renormalised weighted mean, coverage ≥ 0.5, shrinkage `k = 5` towards 50).
- **WPA**: existing logistic model (`wp_model`, AUC 0.83 on the fit games), contribution `wp_credit`: the killer takes 0.5 of the kill's WPA (1 if there is no assistant), the assistants share the other half, the victim carries −1. `wp_wpa_per_min` = 100 × total credit / minutes. `wp_credit` currently credits kills only.
- **Uncertainty**: 95% via Fisher transformation. Reliability: within-window split-half correlation (game hash parity) corrected by Spearman-Brown `2r/(1+r)`.

Reproducible command (from the repository):

```bash
cargo build --release
env WORK="$PWD/impact-work" scripts/ratings-impact.sh
```

(The script reads the first 1,000 lots with hard links from `COLLECT` (default `data`), computes the base in its
working directory `WORK` if it does not exist, writes the CSVs to `OUT` (default `$WORK/out`) and the PNG charts to
`IMG` (default `docs/img`) via Playwright. Pointing `WORK` to a directory where the base was already computed skips
the transform; `PINKWARD_BIN` uses an already built binary; the other environment variables (`LOTS`, `SPLIT`, `KEEP`,
`MEMORY`) are described at the top of `scripts/ratings-impact.sh`.)

## 1. Is WPA per minute a good measure of individual impact?

### Stable from one period to the next, unlike win rate

| role | players | WPA r A/B | WR r A/B | WPA split-half reliability (SB) | WR split-half reliability (SB) |
|---|---:|---:|---:|---:|---:|
| TOP | 900 | **0.476** | 0.077 | 0.507 | 0.062 |
| JUNGLE | 1017 | **0.457** | 0.058 | 0.454 | 0.058 |
| MIDDLE | 1106 | **0.511** | 0.065 | 0.551 | 0.119 |
| BOTTOM | 1135 | **0.458** | 0.042 | 0.494 | 0.035 |
| UTILITY | 1063 | **0.533** | 0.038 | 0.563 | 0.039 |

WPA holds about **0.5** from one window to the next in every role, and its split-half reliability is of the same order (0.45–0.56): it is a property of the player, not single-game noise. Win rate, over windows of 10 to 30 games, has almost no stability (0.04–0.08): it is dominated by binomial noise and teammates. The binomial ceiling estimated in the previous study (~0.3–0.4 for future win rate) is consistent.

![Stability from one window to the next](img/ratings-impact-stability.png)

### Independent of teammate quality

| role | WPA r / teammates same game | WR r / teammates same game | WPA r / teammates other games | WR r / teammates other games | WPA r within player / teammates | WR r within player / teammates | WPA strong−weak gap | WR strong−weak gap |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| TOP | +0.120 | +0.683 | −0.003 | +0.048 | −0.015 | +0.036 | −0.007 | +0.031 |
| JUNGLE | +0.384 | +0.688 | +0.001 | +0.043 | −0.017 | +0.030 | −0.011 | +0.029 |
| MIDDLE | +0.274 | +0.689 | −0.005 | +0.044 | −0.018 | +0.032 | −0.017 | +0.027 |
| BOTTOM | +0.305 | +0.693 | +0.001 | +0.052 | −0.014 | +0.040 | −0.010 | +0.034 |
| UTILITY | +0.398 | +0.714 | +0.004 | +0.053 | −0.009 | +0.039 | −0.002 | +0.036 |

A teammate's quality is their mean WPA/M **excluding the current game** (leave-one-out), so the match result does not contaminate both sides. The player's WPA **does not depend on it at all** (r ≈ 0; within player, −0.01 to −0.02; strong−weak gap −0.017 to −0.002 point/min), whereas win rate does: +0.03 to +0.04 within player, +2.7 to +3.6 win-rate points between strong and weak teammates.

By teammate quality quartile (other games):

| role | WPA q1 | q2 | q3 | q4 | WR q1 | q2 | q3 | q4 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| TOP | −0.067 | −0.069 | −0.065 | −0.072 | 0.467 | 0.496 | 0.513 | 0.528 |
| JUNGLE | +0.130 | +0.131 | +0.133 | +0.127 | 0.473 | 0.494 | 0.512 | 0.526 |
| MIDDLE | +0.034 | +0.031 | +0.026 | +0.023 | 0.472 | 0.498 | 0.511 | 0.525 |
| BOTTOM | −0.068 | −0.063 | −0.064 | −0.067 | 0.463 | 0.498 | 0.514 | 0.531 |
| UTILITY | −0.034 | −0.031 | −0.034 | −0.029 | 0.463 | 0.499 | 0.511 | 0.531 |

The "same game" correlation with teammates (0.12–0.40) is stronger than with their other games (≈ 0), but still **far lower** than that of win rate (0.68–0.71): WPA shares the match context (pace, duration, events), not the team's fate.

![Coupling to teammates](img/ratings-impact-teammates.png)

### What WPA captures and what it misses

Correlations, on the same games, between WPA/M and the other metrics (oriented; 197,000 player-game rows per role):

| metric | TOP | JUNGLE | MIDDLE | BOTTOM | UTILITY |
|---|---:|---:|---:|---:|---:|
| `gold_diff_15` | +0.76 | +0.66 | +0.73 | +0.72 | +0.61 |
| `lane_xp_diff_15` | +0.77 | +0.57 | +0.70 | +0.67 | +0.58 |
| `lane_cs_diff_15` | +0.55 | +0.41 | +0.44 | +0.50 | +0.34 |
| `kill_participation` | +0.48 | +0.38 | +0.47 | +0.47 | +0.37 |
| `fight_damage_per_min` | +0.44 | +0.41 | +0.47 | +0.45 | +0.17 |
| `fight_damage_share` | +0.38 | +0.35 | +0.40 | +0.41 | +0.06 |
| `surv_deaths` | +0.61 | +0.63 | +0.59 | +0.61 | +0.65 |
| `vis_wards_per_min` | +0.04 | +0.03 | −0.00 | +0.07 | +0.05 |
| `vis_control_wards` | +0.09 | +0.06 | +0.08 | +0.11 | +0.06 |
| `vis_wards_killed_per_min` | +0.09 | +0.05 | +0.14 | +0.12 | +0.04 |
| `obj_presence` | +0.14 | +0.06 | +0.09 | +0.21 | +0.10 |
| `fight_teamfight_win_rate` | +0.30 | +0.47 | +0.40 | +0.40 | +0.43 |

![What WPA correlates with](img/ratings-impact-misses.png)

- **What it captures well**: lane differentials (0.55–0.77), damage (0.41–0.47 except UTILITY 0.17), kill participation (0.37–0.48) and especially survival (0.59–0.65). WPA is in fact strongly correlated with gold/XP differentials at 15 min because winning lane brings kills and avoids deaths.
- **What it misses**: **vision** (0.00–0.14, despite very high stability of 0.77–0.93: it is a real skill that WPA does not see), **team objectives** (`obj_presence` 0.06–0.21), and part of macro without events. A support who places many wards is not rewarded by WPA; vision must keep its weight in a complete rating if we want it to be versatile.
- **Role bias**: raw WPA/M means differ: JUNGLE **+0.129**, MIDDLE +0.028, UTILITY −0.033, BOTTOM −0.066, TOP −0.069 point/min. This is not a WPA bug but a consequence of kills/deaths: the support earns 3.8 pts/min as killer and 11.4 as assistants for −16.1 deaths per game, TOP 10.4 + 3.0 for −15.3, etc. We must therefore always rank **by percentile within the role** (which the engine and the ratings already do); a raw WPA/M number is not comparable across roles.
- **Event composition**: kills weigh 20.08 M pts of |WPA| (76% of the total), plates 3.93 M (15%), dragons 1.12 M, barons 0.76 M, the rest < 0.4 M. **Towers and heralds have a negative average WPA** (−0.22 and −0.95 pt per event): the model coefficients are negative (`tower_diff` −0.007, `herald_diff` −0.06 in log-odds), due to collinearity with plates (each tower destroys 5 in this season) and the rest of the state. This does **not** affect the kill WPA (only `kill_diff` and `kill_diff_m` change between before and after a kill), but it makes tower WPA unusable as is.

![Absolute WPA value by event type](img/ratings-impact-events.png)

## 2. Improve attribution? Measurements and decision

All variants were measured on the same split, judged on half 1: stability (correlation between window A and window B of the per-player-role mean) and correlation with future win rate. The "non-kill" variants add events currently not credited to `wp_credit` (plates, towers, inhibitors, dragons, herald, baron, elder, grubs).

| variant | stability (mean of 5 roles) | future win rate r (mean of 5 roles) |
|---|---:|---:|
| **current** (kills; killer 0.5, assistants 0.5, victim −1) | **0.487** | **0.113** |
| victim −0.5 instead of −1 | 0.446 | 0.127 |
| victim −0.75 | 0.458 | 0.122 |
| killer 0.35 / assistants 0.65 | 0.484 | 0.111 |
| killer 0.65 / assistants 0.35 | 0.495 | 0.113 |
| equal shares between killer and assistants | 0.485 | 0.113 |
| without death penalty | 0.557 | 0.109 |
| + non-kill to actor only | 0.441 | 0.109 |
| + non-kill to actor and assistants (like a kill) | 0.447 | 0.112 |
| + non-kill shared equally across the team (1/5) | 0.448 | 0.111 |

Per-role detail: `attribution.csv` in the script's output directory (`OUT`, `$WORK/out` by default): for example BOTTOM stability goes from 0.458 to 0.344 for victim −0.5, and from 0.458 to 0.400 with non-kills; UTILITY from 0.533 to 0.435 and 0.531.

Reading:

- **Killer/assistant split**: no variant is clearly better; killer at 0.65 slightly improves stability in UTILITY (0.561) but lowers future win rate prediction in almost all roles; killer at 0.35 does the reverse. The current 0.5/0.5 rule is a good compromise.
- **Death penalty**: reducing it to 0.5 improves mean future win rate (+0.127) but **collapses stability** in BOTTOM (0.344) and UTILITY (0.435): it is a trade-off, not a net gain. Removing the penalty increases stability (0.557) but removes the "dying costs" information and does not improve future win rate prediction (0.109 against 0.113); it is not a complete impact measure.
- **Unattributed events**: they degrade stability in all roles (0.441–0.448 against 0.487) and do not improve future win rate. Plates, which account for 15% of the absolute WPA value, have no assistant and 32% have no actor; objectives are team events; the tower and the herald have a negative WPA (see above). Attaching them to a player adds team noise and arbitrariness (who got the last hit on a baron?).

**Decision: no change to `transforms/wp/` or `metrics/wp_*.sql`.** All measured variants are either less stable, less predictive, or conceptually incomplete (without death). We keep kill WPA as a reliable target independent of the team, and leave vision, laning, damage and objectives to dedicated metrics (which already exist) rather than forcing them into WPA. `ratings/*.toml` is not modified either.

## 3. Re-validating ratings against future WPA

Ratings recomputed on window A (window percentiles, engine formula, shrinkage `k = 5`), judged on half 1 against mean WPA/M of window B (same role). In parentheses: correlation with future win rate of B.

| role | players | past WPA (A→B) | `overall` | `laning` | `wpa_only` | `imp_auto` | `imp_auto_stab` |
|---|---:|---:|---|---|---|---|---|
| TOP | 411 | +0.495 | +0.422 (+0.190) | +0.362 (+0.177) | **+0.489** (+0.153) | +0.492 (+0.151) | +0.490 (+0.150) |
| JUNGLE | 516 | +0.481 | +0.405 (+0.213) | +0.244 (+0.149) | **+0.476** (+0.216) | +0.453 (+0.227) | +0.436 (+0.222) |
| MIDDLE | 569 | +0.526 | +0.472 (+0.258) | +0.363 (+0.207) | +0.529 (+0.213) | **+0.541** (+0.239) | +0.537 (+0.232) |
| BOTTOM | 548 | +0.462 | +0.329 (+0.096) | +0.228 (+0.067) | +0.449 (+0.040) | +0.483 (+0.007) | **+0.484** (−0.005) |
| UTILITY | 524 | +0.534 | +0.392 (+0.132) | +0.377 (+0.155) | +0.540 (+0.128) | +0.549 (+0.117) | **+0.554** (+0.115) |
| **all (z by role)** | **2568** | **+0.609** | +0.364 (+0.180) | +0.277 (+0.151) | +0.459 (+0.150) | +0.465 (+0.144) | +0.461 (+0.136) |

`wpa_only` = rating containing only `wp_wpa_per_min` (percentile within the role, shrinkage `k = 5` towards 50): it is the "impact rating", directly the smoothed WPA. `imp_auto` and `imp_auto_stab` are weights derived **only on half 0**: `r_WPA_futur` or `r_WPA_futur × stability`, kept if positive in both folds and above `2.6 / sqrt(n)`, normalised so that the maximum is 3 (same rule as the win-rate study).

![Ratings against future WPA](img/ratings-impact-ratings-wpa.png)

![Ratings against future win rate](img/ratings-impact-ratings-wr.png)

### What the numbers say

- **`overall` predicts future WPA (+0.33 to +0.47) but less well than past WPA itself (+0.46 to +0.53)**. Its non-WPA weights (vision in UTILITY, `fight_teamfight_win_rate` everywhere, part of damage and objectives in JUNGLE) dilute the prediction of impact. Controlled for past WPA, `overall` adds almost nothing: partial correlation +0.014 (TOP), −0.016 (JUNGLE), +0.051 (MIDDLE), −0.071 (BOTTOM), +0.049 (UTILITY). `laning` is even further from future WPA.
- **The direct impact rating (`wpa_only`) is very close to past WPA**: it predicts future WPA at +0.45–0.54, better than `overall` in all roles. Shrinkage changes little: `k = 5` gives 0.489 / 0.476 / 0.529 / 0.449 / 0.540 (TOP→UTILITY), `k = 10` 0.491 / 0.476 / 0.532 / 0.451 / 0.538, `k = 20` 0.488 / 0.472 / 0.531 / 0.451 / 0.533, `k = 40` 0.478 / 0.462 / 0.524 / 0.448 / 0.521. A `k` around 10 is slightly better in TOP/MIDDLE/BOTTOM, negligible elsewhere; the engine's `k = 5` fits. On the other hand this rating predicts future win rate less than `overall` (BOTTOM 0.040 against 0.096, TOP 0.153 against 0.190, UTILITY 0.128 against 0.132): normal, it measures something else.
- **Weights derived on impact (`imp_auto`, `imp_auto_stab`) beat `overall` on future WPA in all five roles** (+0.44–0.56 against +0.33–0.47) and **add a clear signal beyond past WPA**: partial correlation with future WPA, controlling for past WPA: TOP +0.122/+0.127, JUNGLE +0.059/+0.037, MIDDLE +0.193/+0.195, BOTTOM +0.199/+0.220, UTILITY +0.227/+0.245 (`imp_auto`/`imp_auto_stab`). This shows they capture dimensions of future impact that past WPA alone does not contain (lane, survival, participation).
- **But they lose win rate**, especially in BOTTOM: `imp_auto_stab` drops there to −0.005 against +0.096 for `overall`. In MIDDLE and JUNGLE they do better or almost as well as `overall` (+0.232 against +0.258; +0.222 against +0.213), in TOP and UTILITY slightly less (+0.150 against +0.190; +0.115 against +0.132). The BOTTOM divergence is real: in this role, `surv_deaths` strongly predicts future WPA (+0.47, positively correlated with WPA) but **negatively/not at all future win rate** (−0.009), while damage per minute predicts future win rate (+0.10) but not future WPA (−0.02). An ADC who dies less has a better future WPA but not a better future win rate — the "impact" target and the "winning" target are not the same thing. Pick one, or keep both ratings.

### Which metrics predict future impact, which are noise

For each role, correlation of the percentile in window A with future WPA/M (fold means; window B) and stability:

| family (metrics) | future WPA r per role (TOP / JUNGLE / MIDDLE / BOTTOM / UTILITY) | reading |
|---|---|---|
| `wp_wpa_per_min` | +0.46 / +0.46 / +0.51 / +0.44 / +0.53 | the base, stable (0.44–0.54) |
| `surv_deaths`, `surv_dead_time_share`, `surv_life_length`, `surv_deaths_per_min_*` | +0.31–0.53 depending on role (BOTTOM 0.47, UTILITY 0.53) | very strong for WPA, very stable (0.62–0.70); noise for win rate in BOTTOM |
| `lane_ka_diff_15`, `lane_xp_diff_15`, `gold_diff_15` | +0.24–0.38 (lane_ka), +0.09–0.34 | lane precedes impact; stability 0.38–0.55 |
| `kill_participation`, `kill_damage_participation` | +0.15–0.30 | participating in kills; stable (0.44–0.53) |
| `fight_duel_win_rate` | +0.20–0.40 | useful but moderate stability (0.22–0.49) |
| `fight_damage_per_min` | +0.10 / +0.10 / +0.16 / −0.02 / −0.04 | predicts win rate, not impact in BOTTOM/UTILITY |
| `vis_wards_per_min`, `vis_control_wards`, `vis_wards_killed_per_min` | ≈ 0 (−0.07 to +0.08) | **noise for future WPA**, very stable (0.77–0.93): describes the role, not future impact |
| `obj_presence`, `obj_dragon_presence`, `obj_team_*` | ≈ 0 (−0.03 to +0.10) | noise for future impact |
| `fight_teamfight_win_rate` | +0.08–0.15 | weak, unstable (0.05–0.09): consequence of the team result |

![Metrics and future WPA](img/ratings-impact-future.png)

### Proposed weights (without touching `ratings/*.toml`)

**Automatic impact weights** (`imp_auto_stab`, derived on half 0; first 12 per role, the rest in `weights.csv` in the script's output directory, `OUT`, `$WORK/out` by default):

- **TOP**: `surv_deaths` 3, `surv_dead_time_share` 2.82, `surv_solo_deaths` 2.82, `surv_deaths_per_min_early` 2.76, `wp_wpa_per_min` 2.58, `surv_deaths_per_min_mid` 2.37, `surv_life_length` 2.32, `fight_duel_win_rate` 2.2, `lane_xp_diff_15` 1.96, `gold_diff_15` 1.76, `lane_ka_diff_15` 1.75, `lane_cs_diff_15` 1.41.
- **JUNGLE**: `wp_wpa_per_min` 3, `eco_gold_share` 2.78, `kill_participation` 2.25, `kill_damage_per_min` 2.22, `surv_deaths_per_min_early` 2.13, `gold_diff_15` 2.1, `surv_deaths` 2.04, `fight_damage_share` 1.9, `kill_damage_participation` 1.88, `surv_deaths_per_min_mid` 1.83, `kill_damage_share` 1.82, `lane_solo_kills` 1.78.
- **MIDDLE**: `surv_dead_time_share` 3, `surv_deaths` 2.91, `surv_deaths_per_min_mid` 2.77, `surv_life_length` 2.61, `surv_deaths_per_min_early` 2.5, `wp_wpa_per_min` 2.48, `surv_solo_deaths` 2.18, `fight_duel_win_rate` 1.63, `surv_tower_deaths` 1.6, `lane_ka_diff_15` 1.58, `surv_gank_deaths` 1.51, `obj_deaths_before_obj` 1.46.
- **BOTTOM**: `surv_dead_time_share` 3, `surv_deaths` 2.95, `surv_deaths_per_min_early` 2.79, `surv_life_length` 2.67, `surv_deaths_per_min_mid` 2.5, `wp_wpa_per_min` 1.77, `surv_solo_deaths` 1.44, `fight_teamfight_survival` 1.2, `obj_deaths_before_obj` 1.2, `lane_cs_15` 1.19, `vis_wards_per_min_early` 1.03, `cs_per_min_10` 0.97.
- **UTILITY**: `surv_deaths` 3, `surv_dead_time_share` 2.94, `surv_deaths_per_min_early` 2.91, `surv_life_length` 2.74, `surv_deaths_per_min_mid` 2.63, `wp_wpa_per_min` 2.28, `surv_gank_deaths` 1.85, `fight_teamfight_survival` 1.68, `surv_deaths_per_min_late` 1.44, `obj_deaths_before_obj` 1.33, `surv_solo_deaths` 1.28, `fight_kp_late` 0.99.

These weights are **very redundant** (several survival metrics measure nearly the same thing over a few games): this is the limit of the automatic rule already seen in the win-rate study. A shorter reasoned proposal, if we want a readable impact rating (to be measured before adoption):

- **TOP**: `wp_wpa_per_min` 3, `surv_deaths` 2.5, `lane_xp_diff_15` 2, `lane_ka_diff_15` 2, `gold_diff_15` 1.5, `kill_participation` 1.5, `fight_damage_per_min` 1, `surv_dead_time_share` 1.
- **JUNGLE**: `wp_wpa_per_min` 3, `kill_participation` 2.5, `gold_diff_15` 2, `surv_deaths` 2, `kill_damage_per_min` 1.5, `lane_ka_diff_15` 1.5, `fight_kp_early` 1.5, `fight_damage_share` 1.5.
- **MIDDLE**: `wp_wpa_per_min` 3, `surv_deaths` 2.5, `lane_xp_diff_15` 2, `lane_ka_diff_15` 2, `gold_diff_15` 1.5, `kill_participation` 1.5, `fight_damage_per_min` 1.
- **BOTTOM**: `surv_deaths` 3, `wp_wpa_per_min` 2.5, `lane_xp_diff_15` 1.5, `gold_diff_15` 1.5, `lane_ka_diff_15` 1, `kill_participation` 1, `surv_dead_time_share` 1.
- **UTILITY**: `surv_deaths` 3, `wp_wpa_per_min` 2.5, `kill_participation` 2, `fight_teamfight_survival` 1.5, `lane_ka_diff_15` 1.5, `surv_life_length` 1.5, `surv_gank_deaths` 1, `fight_kp_mid` 1.

Two safeguards before applying these weights:

1. **An impact rating is not a win-rate rating**: in BOTTOM it trades ~0.10 correlation with future win rate for ~0.15 correlation with future WPA. If `overall` must remain the reference rating for winning, it is better to keep `overall` (removing `fight_teamfight_win_rate`, `obj_presence`/`obj_dragon_presence` in JUNGLE) and offer the impact rating as a separate rating (file `impact.toml`), or an average of the two ratings.
2. The `wpa_only` rating (single weight `wp_wpa_per_min = 1`) is already available without a new file if we want a minimal, very stable "impact" rating; with a `k` of 10, it is slightly better than at 5 in TOP/MIDDLE/BOTTOM. Vision remains at zero in a strict impact rating; it keeps its place in win-rate-oriented ratings.

## Files and reproducibility

- `scripts/ratings-impact.sh`: prepares the base (hard links of the first 1,000 lots, transform), writes the `wp_states`/`wp_events` views from `transforms/wp/`, runs the SQL, the Python summary and the Playwright PNGs.
- `scripts/ratings-impact.sql`: WPA and win-rate targets, stability, split-half reliability, teammates, metric correlations, events, automatic weights, attribution variants.
- `scripts/ratings-impact.py`: report tables and `charts.html` (inline SVG).
- `scripts/ratings-impact-charts.mjs`: captures `charts.html` to PNG via Playwright (`cd web && node …`).
- `docs/img/ratings-impact-{stability,teammates,events,misses,future,ratings-wpa,ratings-wr}.png`.
- No change to `transforms/wp/`, `metrics/wp_*.sql`, `ratings/*.toml` or the Rust code; no commit.

### Doubts and what remains

- **Dataset**: first 1,000 lots of the collection (full histories for the first players read, truncated end of window for the last ones); the 12-day split leaves 411 to 569 players judged per role on half 1, i.e. CIs of ±0.05–0.08 on metric correlations. A validation on a random draw of lots or on the full collection would confirm the figures.
- **WPA and objectives/towers**: the negative coefficient of `tower_diff` and `herald_diff` in the model (collinearity with plates) is a defect of the win-probability model, with no effect on kill WPA (only the kill terms change between before/after a kill), but it should be fixed before ever crediting towers. I did not touch it so as not to change the target and the ratings at the same time.
- **Attribution**: I did not test a damage-weighted split of `riot_kill_damage` (event data available) nor credit to "present" players on objectives; the tested variants (killer/assistants/victim, actor/assistants/team for non-kills) are not clear-cut.
- **Automatic weights**: derived on a single half and selected on a threshold; the many survival metrics are redundant. A ridge on percentiles or a redundancy penalty would be the clean next step, as in the win-rate study.
- **BOTTOM**: the WPA/win-rate divergence there is striking (survival against damage); it is the role where the choice of target changes the ranking most (rank correlation `overall`/`imp_auto_stab` 0.57 against 0.84–0.86 in TOP/JUNGLE/MIDDLE).
