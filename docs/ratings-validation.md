# Les notes prédisent-elles quelque chose ?

Réponse courte : **oui, mais modestement**. Sur 98 558 parties de la collection (Diamant+ EUW, 12/13–12/15), la note `overall` calculée sur les parties antérieures prédit le winrate **suivant** avec une corrélation de **+0,187** (IC 95 % `[+0,15, +0,22]`, n = 3 284 joueurs) contre **+0,037** `[+0,00, +0,07]` pour le winrate passé seul. La relation reste **+0,188** après contrôle du winrate passé (corrélation partielle). Elle prédit aussi faiblement les PL gagnés ensuite : **+0,055** `[+0,01, +0,10]` (contre **−0,089** pour les PL actuels seuls, et **+0,092** pour le winrate de la saison). Le signal est réel mais faible, et les poids actuels laissent de côté quelques métriques utiles tout en donnant du poids à des métriques qui suivent surtout la victoire plutôt qu'elles ne la prédisent.

## Données et méthode

- **Jeu de données** : 1 000 premiers lots de `data/riot` (une collecte Diamant et plus, EUW) reliés par liens durs dans un dossier de travail, calculés avec `pinkward transform` ; `~/pinkward-perf-set/base` (14 816 parties) a servi au premier essai, mais son histoire `riot_league` (9 h) ne permet pas le design LP et ses effectifs par rôle sont trop petits (~100 joueurs jugés). Le jeu final contient **98 558 parties**, **985 580 lignes joueur-partie**, **51 007 joueurs** et **58 métriques au grain partie orientables** (sur 76 au catalogue). `riot_league` est pris entier dans la collection, en lecture seule : 172 646 joueurs, du 13/12 18:46 au 15/12 01:22 (30,4 h).
- **Coupure temporelle** : design `time` : note sur les parties `game_start < 2026-12-01` (61 504 parties), cible sur les parties `>= 2026-12-01` (37 054 parties), dans le même rôle, avec au moins 10 parties avant et 10 après. Les percentiles sont **recalculés fenêtre par fenêtre** (référence : joueurs du rôle ayant au moins 10 valeurs dans la fenêtre ; rang = part strictement en dessous + moitié des ex æquo), et la note applique la formule du moteur (moyenne pondérée renormalisée, couverture ≥ 0,5, shrinkage `k = 5` vers 50). Rien de la fenêtre cible n'entre dans la note.
- **Design LP** : pour chaque joueur, `t0` est la date de sa première capture `riot_league` de la fenêtre (solde solo Q filtré du rang) ; la note porte sur les parties avant ce `t0`, la cible est le changement entre la première et la dernière capture quand elles sont séparées de ≥ 12 h : `d_lp = ladder(last) - ladder(first)` (échelle continue à travers les divisions), `d_games`, `d_wr`. L'argmax de `d_lp` n'utilise jamais de partie postérieure à `t0`. Les joueurs sont séparés en deux moitiés par `hash(player_id) % 2` : **toutes les séparations d'apprentissage/jugement sont faites sur la moitié 1**, jamais sur les mêmes joueurs que ceux qui ont servi à choisir les poids. Pour la dérivation des poids automatiques, la moitié 0 est encore coupée en deux (hash % 4) et une métrique n'est retenue que si elle est positive dans les deux plis.
- **Métriques** : corrélation de Pearson entre le percentile de la métrique dans la fenêtre A et (i) le winrate futur dans B (`r future WR`), (ii) le winrate de la même fenêtre A (`r même fenêtre`), et stabilité = corrélation entre les percentiles de A et de B pour la même métrique et le même rôle (joueurs ayant ≥ 10 valeurs dans les deux fenêtres). Les IC 95 % sont donnés par transformation de Fisher ; le « plafond » est une estimation du bruit binomial (variance observée − variance binomiale moyenne), plafonné à 0, donc grossier pour les rôles à petits effectifs.
- **Vérification** : sur toutes les parties, la note recalculée par le script coïncide avec `player_rating` du moteur à `r = 0,999998–0,999999` et un écart maximal de 0,09 (arrondi à 0,1 dans le moteur). Voir `scripts/ratings-validation.sql` et `scripts/ratings-validation.py`.

Commande reproductible (depuis le dépôt) :

```bash
cargo build --release
env WORK=/tmp/validation LOTS=1000 KEEP=1 scripts/ratings-validation.sh
```

(Le script crée des liens durs vers la collection en lecture seule, calcule la base si elle n'existe pas, écrit les CSV dans `$WORK/out` et les SVG dans `docs/img`. `BASE=/home/noe/pinkward-perf-set/base LEAGUE=/home/noe/pinkward-collect/data/riot/riot_league` utilise le jeu de perf et l'historique LP complet.)

## 1. La note prédit-elle le winrate futur ?

Moitié 1 des joueurs, mêmes rôles, ≥ 10 parties avant et après la coupure.

| rôle | joueurs | plafond | WR passé (rôle) | WR passé (tous rôles) | `overall` | `laning` | `pred` | `pred_stab` | `overall` net du WR passé |
|---|---:|---:|---|---|---|---|---|---|---:|
| TOP | 582 | 0,36 | +0,008 [-0,07, +0,09] | −0,003 [-0,08, +0,08] | **+0,165** [+0,08, +0,24] | +0,157 [+0,08, +0,24] | +0,137 [+0,06, +0,22] | +0,134 [+0,05, +0,21] | +0,174 |
| JUNGLE | 651 | 0,43 | +0,039 [-0,04, +0,12] | +0,048 [-0,03, +0,12] | **+0,190** [+0,12, +0,26] | +0,109 [+0,03, +0,18] | +0,175 [+0,10, +0,25] | +0,165 [+0,09, +0,24] | +0,191 |
| MIDDLE | 683 | 0,40 | +0,052 [-0,02, +0,13] | +0,077 [+0,00, +0,15] | **+0,246** [+0,17, +0,32] | +0,206 [+0,13, +0,28] | +0,195 [+0,12, +0,27] | +0,187 [+0,11, +0,26] | +0,247 |
| BOTTOM | 711 | 0,00* | +0,063 [-0,01, +0,14] | +0,059 [-0,01, +0,13] | **+0,162** [+0,09, +0,23] | +0,121 [+0,05, +0,19] | +0,151 [+0,08, +0,22] | +0,152 [+0,08, +0,22] | +0,151 |
| UTILITY | 657 | 0,00* | +0,015 [-0,06, +0,09] | −0,014 [-0,09, +0,06] | **+0,161** [+0,09, +0,23] | +0,133 [+0,06, +0,21] | +0,093 [+0,02, +0,17] | +0,071 [-0,01, +0,15] | +0,164 |
| **tous rôles** | **3 284** | 0,30 | +0,037 [+0,00, +0,07] | +0,035 [+0,00, +0,07] | **+0,187** [+0,15, +0,22] | +0,146 [+0,11, +0,18] | +0,154 [+0,12, +0,19] | +0,146 [+0,11, +0,18] | **+0,188** |

\* Plafond estimé négatif, ramené à 0 : l'estimateur de bruit binomial est trop grossier à ces effectifs ; les estimations de corrélation et leurs IC restent, eux, significatifs.

![Corrélation avec le winrate après la coupure](img/ratings-validation-time.svg)

À retenir :

- **`overall` bat nettement le winrate passé** dans les cinq rôles (sauf UTILITY où `overall` reste à +0,161 contre +0,015, mais `pred/pred_stab` sont plus faibles). Le winrate passé d'une fenêtre de 18 jours ne prédit quasiment rien des 12 jours suivants ; la note, qui agrège des métriques de jeu, un peu plus.
- **`laning` est presque aussi prédictif** que `overall` pour TOP et MIDDLE, mais moins pour JUNGLE et BOTTOM. Les deux notes sont très redondantes par construction (métriques de lane communes).
- **`pred` et `pred_stab`** (poids dérivés uniquement sur la moitié 0, voir § 3) approchent `overall` mais ne le dépassent jamais globalement ; ils améliorent JUNGLE et BOTTOM, et restent en retrait en MIDDLE et surtout UTILITY. Leur gain n'est pas de la magie : ils ne font que remplacer des poids choisis à la main par des poids estimés sur une seule moitié, avec du bruit d'échantillonnage.
- Le **contrôle par le winrate passé** (`overall` net) reste autour de +0,15 à +0,25 par rôle : la note n'est pas qu'un déguisement du winrate passé.
- Les plafonds estiment qu'avec des fenêtres de ~10–30 parties par joueur, le bruit binomial limite mécaniquement les corrélations autour de 0,3–0,4 ; le +0,19 observé n'est pas négligeable par rapport à cette limite.

## 2. La note prédit-elle les LP gagnés ?

Design LP, moitié 1, rôle principal, ≥ 3 parties classées entre les deux captures (≥ 12 h d'écart).

**LP gagnés (`d_lp`), 1 903 joueurs**

| rôle | joueurs | LP actuels seuls (`ladder0`) | WR saison (`season_wr`) | WR fenêtre (`wr_a`) | `overall` | `laning` | `pred` | `pred_stab` |
|---|---:|---|---|---|---|---|---|---|
| TOP | 277 | −0,127 [-0,24, −0,01] | +0,062 [-0,06, +0,18] | +0,036 [-0,08, +0,15] | +0,117 [-0,00, +0,23] | +0,105 [-0,01, +0,22] | +0,109 [-0,01, +0,22] | +0,113 [-0,00, +0,23] |
| JUNGLE | 365 | −0,085 [-0,19, +0,02] | +0,124 [+0,02, +0,22] | +0,021 [-0,08, +0,12] | +0,041 [-0,06, +0,14] | +0,064 [-0,04, +0,17] | +0,092 [-0,01, +0,19] | +0,094 [-0,01, +0,20] |
| MIDDLE | 477 | −0,107 [-0,19, −0,02] | +0,173 [+0,08, +0,26] | +0,033 [-0,06, +0,12] | +0,030 [-0,06, +0,12] | +0,048 [-0,04, +0,14] | +0,050 [-0,04, +0,14] | +0,047 [-0,04, +0,14] |
| BOTTOM | 430 | −0,046 [-0,14, +0,05] | −0,020 [-0,11, +0,07] | −0,089 [-0,18, +0,01] | +0,090 [-0,00, +0,18] | +0,109 [+0,01, +0,20] | +0,089 [-0,01, +0,18] | +0,093 [-0,00, +0,19] |
| UTILITY | 354 | −0,105 [-0,21, −0,00] | +0,094 [-0,01, +0,20] | −0,044 [-0,15, +0,06] | +0,004 [-0,10, +0,11] | −0,017 [-0,12, +0,09] | +0,028 [-0,08, +0,13] | +0,058 [-0,05, +0,16] |
| **tous** | **1 903** | **−0,089** [-0,13, −0,04] | **+0,092** [+0,05, +0,14] | −0,009 [-0,05, +0,04] | **+0,055** [+0,01, +0,10] | **+0,065** [+0,02, +0,11] | **+0,071** [+0,03, +0,12] | **+0,077** [+0,03, +0,12] |

- **Les PL actuels seuls prédisent l'inverse** de ce qu'on veut prédire (`−0,089`) : c'est de la régression vers la moyenne sur 30 h, un joueur haut peut difficilement monter plus. Ce n'est pas un prédicteur utile de progression.
- Le chiffre le plus solide pour les notes est le **LP par partie** (`+0,048` pour `overall`, `+0,066` pour `pred_stab`) et le **LP gagné** (`+0,055` à `+0,077`), du même ordre que le **winrate de la saison** (`+0,092`, qui contient plus d'historique et n'est pas aligné sur la fenêtre de 18 jours). Le winrate de la fenêtre `wr_a` seul ne prédit presque rien (`−0,009`).
- Par rôle, le signal LP est surtout porté par **TOP et BOTTOM** (`+0,09` à `+0,11`), plus faible en MIDDLE (`+0,03` à `+0,05`), UTILITY (`+0,00` à `+0,06`) et JUNGLE. **Winrate futur ≥ 10 parties** (504 joueurs au total, 80–128 par rôle) : `overall` +0,017 `[-0,07, +0,10]`, `laning` +0,060 `[-0,03, +0,15]`, `pred_stab` +0,079 `[-0,01, +0,16]`, `ladder0` −0,079 `[-0,17, +0,01]` ; les IC sont trop larges par rôle pour trancher.
- **Limite** : la cible LP est estimée sur ~30 h (quelques captures par joueur) ; les coefficients pour chaque rôle sont donc bruités, et `pred`/`pred_stab` ont été choisis sur la moitié 0 (hot de sélection contrôlé par la moitié 1). La faiblesse du signal LP ne signifie pas que la note ne vaut rien : le winrate futur et les LP sont deux cibles différentes, et la note est une moyenne de percentiles, pas un modèle de gain de PL.

## 3. Métriques : pouvoir prédictif, stabilité, et pièges

Chiffres sur les deux moitiés (les corrélations de la colonne « futur » sont donc calculées sur ~1 200–1 450 joueurs par rôle, les métriques de fin de phase sur ~650–820). Le tableau complet par rôle est dans `metric_stats.csv` ; la figure suivante place chaque métrique et chaque rôle.

![Stabilité et corrélation avec le winrate futur](img/ratings-validation-metrics.svg)

### Ce qui prédit et se répète

- **Écarts de lane à 15 min** (`gold_diff_15`, `lane_xp_diff_15`, `lane_cs_diff_15`) : `r future` +0,11 à +0,17, stabilité 0,34–0,65 selon le rôle. Bon compromis et présents dans `overall` (TOP/MIDDLE) et `laning`.
- **Dégâts par minute et part de dégâts** (`fight_damage_per_min*`, `fight_damage_share`, `fight_damage_per_gold`) : `r future` +0,11 à +0,17, stabilité 0,55–0,71 ; c'est le cœur des rôles BOTTOM et JUNGLE, et une métrique à renforcer en MIDDLE/TOP.
- **Participation aux kills** (`kill_participation`, `fight_kp_early/mid`) : +0,11 à +0,17, stabilité 0,3–0,5. Très bonne en JUNGLE/UTILITY, utile en TOP/MIDDLE.
- **Win probability ajoutée** (`wp_wpa_per_min`) : +0,10 à +0,14, stabilité 0,44–0,54 ; solide mais moins corrélée que les écarts de lane à TOP/MIDDLE. Elle reste un bon agrégat et pèse déjà 3 dans les fichiers.
- **Survie** (`surv_deaths`, `surv_deaths_per_min_*`, `surv_life_length`) : corrélations modestes (+0,02 à +0,08 selon rôle) mais stabilité élevée (0,6–0,7) ; poids faible justifié, sauf peut-être en UTILITY où `surv_deaths` (+0,062) et `surv_life_length` (+0,062) valent plus que son poids actuel 0,5.
- **Vision** (`vis_wards_per_min`, `vis_control_wards`, `vis_wards_killed_per_min`) : **très stable** (0,77–0,93) mais **peu prédictif** (+0,01 à +0,07 ; en UTILITY +0,04 à +0,085, maximum pour `vis_wards_per_min_late`). Elle décrit le rôle, pas le gain de winrate futur.

### Ce qui suit la victoire sans la prédire (piège)

Ces métriques ont une forte corrélation **avec le winrate de la même fenêtre** et une stabilité quasi nulle, ce qui est le signe qu'elles sont une **conséquence** de la victoire ou du score collectif plutôt qu'une compétence individuelle :

| métrique (rôle) | r même fenêtre | r futur | stabilité |
|---|---:|---:|---:|
| `fight_teamfight_win_rate` (tous rôles) | +0,60 à +0,66 | +0,016 à +0,071 | 0,05–0,09 |
| `obj_team_barons`, `obj_first_baron` | +0,40 à +0,56 | −0,02 à +0,04 | 0,01–0,13 |
| `obj_team_dragons` | +0,40 à +0,55 | −0,03 à +0,06 | 0,03–0,31 |
| `obj_presence` (JUNGLE : poids 2 actuel) | +0,02 | +0,039 | 0,18 |
| `obj_dragon_presence` (JUNGLE : poids 1 actuel) | −0,01 | +0,013 | 0,17 |

`fight_teamfight_win_rate` est présent dans le `overall` actuel avec un poids 1 dans tous les rôles (poids commun) : c'est le poids le plus discutable. `obj_turret_damage_per_min` (poids 1 en TOP, r futur +0,021, stabilité 0,70) et `surv_deaths` en BOTTOM (+0,024) sont aussi faibles.

### Tableau des métriques actuellement pondérées dans `overall`

| rôle | métrique | poids | r futur WR | stabilité | r même fenêtre |
|---|---|---:|---|---:|---:|
| TOP | `gold_diff_15` | 2 | +0,156 [+0,10, +0,21] | 0,52 | +0,24 |
| TOP | `lane_cs_diff_15` | 1 | +0,145 [+0,09, +0,20] | 0,65 | +0,15 |
| TOP | `lane_xp_diff_15` | 1 | +0,145 [+0,09, +0,20] | 0,47 | +0,25 |
| TOP | `wp_wpa_per_min` | 3 | +0,123 [+0,07, +0,18] | 0,44 | +0,36 |
| TOP | `fight_damage_per_min` | 1 | +0,120 [+0,06, +0,18] | 0,67 | +0,18 |
| TOP | `kill_participation` | 1,5 | +0,109 [+0,05, +0,16] | 0,41 | +0,15 |
| TOP | `surv_deaths` | 1 | +0,068 [+0,01, +0,12] | 0,67 | +0,27 |
| TOP | `fight_teamfight_win_rate` | 1 | +0,059 [+0,00, +0,12] | 0,09 | +0,60 |
| TOP | `obj_turret_damage_per_min` | 1 | +0,021 [-0,04, +0,08] | 0,70 | +0,22 |
| JUNGLE | `kill_participation` | 1 | +0,165 [+0,11, +0,22] | 0,49 | +0,09 |
| JUNGLE | `wp_wpa_per_min` | 3 | +0,144 [+0,09, +0,20] | 0,46 | +0,39 |
| JUNGLE | `fight_kp_early` | 1 | +0,132 [+0,08, +0,19] | 0,44 | +0,03 |
| JUNGLE | `gold_diff_15` | 2 | +0,112 [+0,06, +0,17] | 0,46 | +0,26 |
| JUNGLE | `lane_ka_diff_15` | 1 | +0,105 [+0,05, +0,16] | 0,34 | +0,32 |
| JUNGLE | `fight_teamfight_win_rate` | 1 | +0,045 [-0,01, +0,10] | 0,07 | +0,65 |
| JUNGLE | `obj_presence` | 2 | +0,039 [-0,02, +0,09] | 0,18 | +0,02 |
| JUNGLE | `surv_deaths` | 1 | +0,034 [-0,02, +0,09] | 0,60 | +0,31 |
| JUNGLE | `obj_dragon_presence` | 1 | +0,013 [-0,04, +0,07] | 0,17 | −0,01 |
| MIDDLE | `lane_xp_diff_15` | 1 | +0,169 [+0,12, +0,22] | 0,44 | +0,31 |
| MIDDLE | `gold_diff_15` | 2 | +0,155 [+0,10, +0,21] | 0,47 | +0,30 |
| MIDDLE | `lane_cs_diff_15` | 1 | +0,152 [+0,10, +0,20] | 0,68 | +0,17 |
| MIDDLE | `fight_damage_per_min` | 1,5 | +0,143 [+0,09, +0,19] | 0,64 | +0,23 |
| MIDDLE | `wp_wpa_per_min` | 3 | +0,130 [+0,08, +0,18] | 0,50 | +0,38 |
| MIDDLE | `kill_participation` | 2 | +0,117 [+0,06, +0,17] | 0,49 | +0,16 |
| MIDDLE | `surv_deaths` | 1 | +0,071 [+0,02, +0,12] | 0,70 | +0,23 |
| MIDDLE | `fight_teamfight_win_rate` | 1 | +0,016 [-0,04, +0,07] | 0,07 | +0,66 |
| BOTTOM | `fight_damage_share` | 1 | +0,150 [+0,10, +0,20] | 0,62 | +0,20 |
| BOTTOM | `fight_damage_per_min` | 2 | +0,137 [+0,09, +0,19] | 0,56 | +0,30 |
| BOTTOM | `gold_diff_15` | 2 | +0,119 [+0,07, +0,17] | 0,34 | +0,37 |
| BOTTOM | `lane_cs_diff_15` | 1 | +0,109 [+0,06, +0,16] | 0,50 | +0,24 |
| BOTTOM | `kill_participation` | 1,5 | +0,108 [+0,06, +0,16] | 0,38 | +0,21 |
| BOTTOM | `wp_wpa_per_min` | 3 | +0,106 [+0,05, +0,16] | 0,48 | +0,39 |
| BOTTOM | `fight_teamfight_win_rate` | 1 | +0,045 [-0,01, +0,10] | 0,05 | +0,65 |
| BOTTOM | `fight_teamfight_survival` | 1 | +0,039 [-0,01, +0,09] | 0,39 | +0,38 |
| BOTTOM | `surv_deaths` | 1 | +0,024 [-0,03, +0,08] | 0,67 | +0,22 |
| UTILITY | `kill_participation` | 3 | +0,123 [+0,07, +0,18] | 0,48 | +0,12 |
| UTILITY | `wp_wpa_per_min` | 3 | +0,106 [+0,05, +0,16] | 0,54 | +0,32 |
| UTILITY | `vis_wards_per_min` | 2 | +0,063 [+0,01, +0,12] | 0,89 | +0,02 |
| UTILITY | `vis_control_wards` | 1 | +0,041 [-0,01, +0,09] | 0,91 | +0,02 |
| UTILITY | `vis_wards_killed_per_min` | 1 | +0,071 [+0,02, +0,12] | 0,77 | +0,07 |
| UTILITY | `fight_teamfight_win_rate` | 1 | +0,071 [+0,02, +0,12] | 0,09 | +0,66 |
| UTILITY | `surv_deaths` | 0,5 | +0,062 [+0,01, +0,12] | 0,71 | +0,20 |

Métriques fortes actuellement absentes : `fight_damage_per_min_late` (+0,169) et `fight_damage_per_min_mid` (+0,162) en BOTTOM ; `lane_ka_diff_15` (+0,126) et `fight_teamfight_survival` (+0,114) en UTILITY ; `fight_damage_share` (+0,175) et `fight_damage_per_min_mid` (+0,157) en MIDDLE.

## 4. Poids proposés (sans les appliquer)

### Règle automatique testée

Dans le script, une métrique n'entre dans un schéma automatique que si, sur la **moitié 0**, (i) son `r future` agrégé dépasse `2,6 / sqrt(n)`, (ii) elle est positive dans les deux plis de cette moitié, et (iii) sa stabilité est positive dans les deux plis. Les poids valent alors `r future` (schéma `pred`) ou `r future × stabilité` (schéma `pred_stab`), normalisés pour que le maximum vaille 3.

Résultat sur la moitié 0 (détail par rôle dans `weights.csv`) :

Poids `pred_stab` obtenus (les poids `pred` diffèrent seulement par l'absence du facteur stabilité et sont dans `weights.csv`) :

- **TOP** : `lane_cs_15` 3, `gold_diff_15` 2,81, `fight_damage_per_min_late` 2,75, `lane_cs_diff_15` 2,70, `cs_per_min_10` 2,63, `lane_cs_5` 2,54, `lane_xp_diff_15` 2,32, `fight_damage_per_min_mid` 2,30, `lane_level6_time` 1,58, `wp_wpa_per_min` 1,42, `lane_ka_diff_15` 1,29, `obj_deaths_before_obj` 1,23, `obj_first_baron` 0,86. `fight_teamfight_win_rate` est exclu.
- **JUNGLE** : `fight_damage_share` 3, `fight_damage_per_min` 2,98, `fight_damage_per_min_early` 2,55, `fight_damage_per_gold` 2,49, `kill_participation` 1,89, `gold_diff_15` 1,62, `fight_kp_early` 1,60, `lane_xp_diff_15` 1,48, `wp_wpa_per_min` 1,29, `lane_ka_diff_15` 1,16, `fight_kp_mid` 1,15. Les métriques d'objectifs disparaissent.
- **MIDDLE** : `lane_cs_diff_15` 3, `lane_cs_15` 2,68, `lane_xp_diff_15` 1,97, `gold_diff_15` 1,90. Proposition trop étroite : `fight_damage_share` (+0,175) et `fight_damage_per_min` (+0,130) sont écartés par le seuil sur la moitié 0 alors qu'ils sont parmi les meilleurs sur l'ensemble.
- **BOTTOM** : `fight_damage_per_min_early` 3, `fight_damage_per_min_mid` 2,96, `fight_damage_share` 2,55, `vis_team_ward_share` 2,38, `fight_damage_per_min` 2,32, `fight_damage_per_gold` 2,09, `prof_first_legendary` 2,08, `cs_per_min_10` 2,04, `fight_damage_per_min_late` 1,91, `kill_participation` 1,21, `gold_diff_15` 1,20, `fight_kp_mid` 1,07, `fight_kp_early` 0,99. `fight_teamfight_win_rate`, `surv_deaths` et `fight_teamfight_survival` disparaissent.
- **UTILITY** : `prof_first_legendary` 3, `fight_teamfight_survival` 2,78, `kill_participation` 2,18, `lane_ka_diff_15` 0,76, `fight_teamfight_win_rate` 0,47. La règle écarte presque toute la vision (peu prédictive), mais elle garde `fight_teamfight_win_rate` (instable) et rate `vis_wards_per_min_late` (+0,085, très stable) ; d'où sa performance décevante (+0,071 contre +0,161 pour `overall`).

**Bilan de la règle automatique** : principe sain (pouvoir prédictif × stabilité, par rôle, sélection hors échantillon), mais **seuils trop durs et variance de la moitié 0** : elle retrouve les grandes familles utiles (lane TOP/MIDDLE, dégâts JUNGLE/BOTTOM) mais perd des métriques solides en MIDDLE/UTILITY et sa performance jugée sur la moitié 1 reste en dessous de `overall`. À utiliser comme garde-fou ou pour proposer, pas comme remplacement brut.

### Proposition raisonnée (à décider)

Je proposerais de **garder la structure de `overall`** et de faire des changements ciblés, justifiés par les corrélations futures et la stabilité :

- **Retirer ou baisser fortement** `fight_teamfight_win_rate` (poids 1 partout ; r futur ≤ 0,071, stabilité 0,05–0,09, forte corrélation avec le winrate de la même fenêtre → conséquence de la victoire), `obj_presence` (poids 2 en JUNGLE) et `obj_dragon_presence` (poids 1 en JUNGLE), `obj_turret_damage_per_min` en TOP, `surv_deaths` en BOTTOM ; conserver `fight_kp_early` en JUNGLE (r +0,132) plutôt que les objectifs ; laisser `surv_deaths` à 0,5 en UTILITY ou le remonter légèrement à 1.
- **Augmenter / ajouter** dans chaque rôle les métriques à la fois prédictives et stables :
  - TOP : `gold_diff_15` 3, `lane_cs_diff_15` 2,5, `lane_xp_diff_15` 2,5, `fight_damage_per_min_mid` 2, `fight_damage_per_min_late` 2, `fight_damage_per_min` 2, `fight_damage_share` 1,5, `wp_wpa_per_min` 2, `kill_participation` 1,5, `lane_ka_diff_15` 1,5, `surv_deaths` 1.
  - JUNGLE : `kill_participation` 3, `fight_damage_per_min` 2,5, `fight_damage_share` 2,5, `fight_damage_per_min_early` 2, `fight_kp_early` 2, `wp_wpa_per_min` 2,5, `gold_diff_15` 2, `lane_ka_diff_15` 1,5, `lane_xp_diff_15` 1,5, `surv_deaths` 1.
  - MIDDLE : `lane_xp_diff_15` 3, `lane_cs_diff_15` 3, `gold_diff_15` 2,5, `fight_damage_share` 2,5, `fight_damage_per_min` 2, `fight_damage_per_min_mid` 2, `wp_wpa_per_min` 2,5, `kill_participation` 2, `surv_deaths` 1.
  - BOTTOM : `fight_damage_per_min_late` 3, `fight_damage_per_min_mid` 3, `fight_damage_per_min` 2,5, `fight_damage_share` 2,5, `fight_damage_per_min_early` 2, `gold_diff_15` 2, `wp_wpa_per_min` 2,5, `kill_participation` 1,5, `lane_cs_diff_15` 1,5, `prof_first_legendary` 1,5.
  - UTILITY : `kill_participation` 3, `lane_ka_diff_15` 2,5, `fight_teamfight_survival` 2,5, `wp_wpa_per_min` 2,5, `fight_kp_early` 2, `lane_xp_diff_15` 1,5, `vis_wards_per_min` 1,5, `vis_wards_per_min_late` 1,5, `vis_control_wards` 1, `vis_wards_killed_per_min` 1, `surv_deaths` 1.
- Ces pondérations sont des ordres de grandeur, pas un ajustement fin : les IC des corrélations de métriques sont de ±0,05–0,08 par rôle, et la note est une moyenne de percentiles (les redondances entre métriques de lane ou de dégâts sont fortes). Un réglage automatique propre demanderait une validation croisée sur plusieurs fenêtres et une pénalité de redondance ; ce n'est pas nécessaire pour la V1 si on se contente de retirer les poids manifestement morts et de renforcer les meilleurs.

### Effet sur les joueurs en tête

Sur toutes les parties (joueurs avec ≥ 20 parties dans leur rôle principal), `pred_stab` change modérément le classement de `overall` ; le tableau donne la corrélation de rang, le recouvrement du top 20 et les moyennes de PL/winrate des deux tops :

| rôle | joueurs | corr. rang overall/pred_stab | top 20 communs | top 20 overall : PL, WR | top 20 pred_stab : PL, WR |
|---|---:|---:|---:|---|---|
| TOP | 1 593 | 0,84 | 8 | 1 297 PL, 65,6 % | 1 587 PL, 61,3 % |
| JUNGLE | 2 058 | 0,54 | 3 | 1 249 PL, 63,2 % | 1 041 PL, 61,4 % |
| MIDDLE | 2 031 | 0,69 | 4 | 1 555 PL, 66,1 % | 1 607 PL, 59,8 % |
| BOTTOM | 2 029 | 0,69 | 11 | 1 266 PL, 71,3 % | 1 369 PL, 64,0 % |
| UTILITY | 2 094 | 0,65 | 4 | 1 423 PL, 58,4 % | 1 289 PL, 60,4 % |

- Le **top 20 change fortement** (3 à 11 joueurs en commun) : les poids mesurés favorisent les spécialistes de lane/dégâts et déplacent des joueurs à fort LP/WR qui étaient portés par les métriques stables mais peu prédictives (vision, objectifs, survie) ou par `fight_teamfight_win_rate`.
- Exemples : en TOP, `ARGIE Camille#SB6` (74 %, 2 303 PL) est 1er avec `overall` et 10e avec `pred_stab`, tandis que `G4KG05#0023` (66 %, 2 265 PL) passe 4e → 1er et `SCHIZO POSTER#redit` (64 %, 791 PL) 9e → 2e. En MIDDLE, `Monkey D Dyenn#SB6` (70 %, 1 363 PL) reste 1er ; `yüzenköfte#EUW` (68 %, 2 561 PL) entre dans le top 3 de `pred_stab` alors qu'il n'est pas dans le top 10 de `overall`. En BOTTOM, `Upset#1006` (74 %, 2 358 PL) monte de 7e à 1er. En UTILITY, `Rekkles#1996` (63 %, 1 788 PL) reste 1er ; le top 20 `pred_stab` a un LP moyen plus faible que celui de `overall` (1 289 contre 1 423 PL) pour un winrate moyen voisin.
- **Conséquence** : le schéma mesuré n'est pas « meilleur » pour faire un classement de prestige (il échange du LP/WR actuel contre de la prédiction de winrate futur) ; c'est cohérent avec sa cible. La proposition retenue devrait donc rester proche de `overall`, en corrigeant les poids morts, plutôt que d'adopter tel quel `pred_stab`.

## Fichiers et reproductibilité

- `scripts/ratings-validation.sh` : prépare la base (liens durs, transform), lance le SQL et le résumé Python.
- `scripts/ratings-validation.sql` : designs `time` / `lp` / `all`, métriques, poids automatiques, vérification moteur, tops.
- `scripts/ratings-validation.py` : tableaux du rapport (sortie standard) et graphiques SVG.
- `docs/img/ratings-validation-time.svg`, `docs/img/ratings-validation-metrics.svg`.
- Aucun changement dans `ratings/*.toml` ni dans le Rust ; pas de commit.

### Doutes et ce qui reste

- Le jeu de 100 000 parties vient des **premiers lots** de la collecte (début du crawl, historiques de 30 jours) : les joueurs lus en fin de fenêtre peuvent avoir un historique tronqué, ce qui atténue probablement un peu les corrélations et la stabilité. Une validation sur un tirage aléatoire de lots ou sur `~/pinkward-collect` complet (une passe de plusieurs minutes/heures, non faite ici) confirmerait les chiffres.
- La **cible LP** ne porte que sur ~30 h de captures, avec des joueurs de rangs différents et peu de parties ; le signal LP (`+0,06` à `+0,08`) reste à confirmer sur plusieurs jours. Le fait que `ladder0` prédise négativement le changement de LP est mécanique (régression vers la moyenne) et ne doit pas être lu comme « être haut fait perdre des PL ».
- `pred`/`pred_stab` sont dérivés sur une seule moitié : les métriques retenues près du seuil (notamment MIDDLE et UTILITY) sont instables. Un schéma automatique en production devrait être régularisé (régression ridge sur les percentiles ou pénalité de redondance) et réévalué sur plusieurs coupures.
- Les corrélations sont descriptives : une métrique comme `wp_wpa_per_min` ou les dégâts est en partie calculée à partir de la même partie que le winrate de la fenêtre ; le design temporel évite la fuite vers la fenêtre suivante, mais ne prouve pas de causalité (améliorer les dégâts ne garantit pas de gagner).
