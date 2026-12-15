# Une note d'impact : le WPA comme cible, ce qu'il vaut et ce qu'il rate

Réponse courte : **le WPA par minute est une bien meilleure cible individuelle que le winrate**. Sur 98 558 parties de la collection (Diamant+ EUW), sa corrélation d'une fenêtre de 12 jours à la suivante est de **+0,46 à +0,53** selon le rôle (fiabilité split-half 0,45–0,56), contre **+0,04 à +0,08** pour le winrate (0,04–0,12). Il est **indépendant de la qualité des coéquipiers** : corrélation avec la qualité des coéquipiers calculée sur leurs *autres* parties entre −0,005 et +0,004 (dans le joueur : −0,009 à −0,018), quand le winrate corrèle +0,043 à +0,053 avec la même qualité ; entre le quartile de coéquipiers le plus faible et le plus fort, le winrate passe de 46–47 % à 52–53 % pendant que le WPA reste plat. Il capte surtout la lane, les combats et la survie, **très mal la vision et les objectifs** (corrélations ≈ 0), et **son attribution actuelle n'est pas améliorable de façon nette** : toutes les variantes mesurées (crédit des objectifs, tours, plaques, autre partage tueur/assistants/victime) baissent la stabilité ou la prédiction. Enfin, la note `overall` prédit le WPA futur (+0,33 à +0,47 par rôle) mais **moins bien que le WPA passé lui-même** (+0,46 à +0,53), et n'ajoute presque rien au-delà de lui (corrélation partielle ≈ 0). Des poids dérivés sur l'impact futur (survie, lane, participation ; vision et objectifs quasi absents) battent `overall` sur le WPA futur dans tous les rôles (+0,44 à +0,55, 0,44 en JUNGLE) mais perdent du winrate, surtout en BOTTOM : les deux cibles divergent.

## Données et méthode

- **Jeu de données** : les 1 000 premiers lots de `data/riot` (une collecte Diamant et plus, EUW) reliés par liens durs, calculés avec `pinkward transform` : **99 978 parties** (1 420 remakes), **98 558 parties retenues**, **985 580 lignes joueur-partie**, **51 007 joueurs**, **79 métriques** dont 58 orientables au grain partie. Parties du 13/11 19:00 au 13/12 21:58.
- **Coupure temporelle** : fenêtre A `game_start < 2026-12-05`, fenêtre B après, même rôle, au moins 10 parties dans chacune : **5 221 couples joueur-rôle** jugés (900 à 1 135 par rôle). Les percentiles de chaque métrique sont **recalculés fenêtre par fenêtre** (référence : joueurs du rôle avec ≥ 10 valeurs dans la fenêtre ; rang = part strictement en dessous + moitié des ex æquo). Rien de la fenêtre B n'entre dans une note de la fenêtre A.
- **Cibles** : (i) winrate de la fenêtre B, (ii) **WPA par minute futur** (`wp_wpa_per_min` moyen dans B, même rôle). Pour les corrélations tous rôles confondus, le WPA est standardisé par rôle (moyenne/écart du rôle) ; par rôle, Pearson sur les moyennes brutes suffit.
- **Échantillons** : moitié 0 (`hash(player_id) % 2 == 0`, encore coupée en deux plis `% 4`) pour dériver les poids et contrôler le sur-ajustement ; moitié 1 pour juger. Les notes actuelles (`overall`, `laning`) sont recalculées par le script avec la même formule que le moteur (moyenne pondérée renormalisée, couverture ≥ 0,5, rétrécissement `k = 5` vers 50).
- **WPA** : modèle logistique existant (`wp_model`, AUC 0,83 sur les parties de fit), contribution `wp_credit` : le tueur prend 0,5 du WPA du kill (1 s'il n'y a pas d'assistant), les assistants se partagent l'autre moitié, la victime porte −1. `wp_wpa_per_min` = 100 × crédit total / minutes. `wp_credit` ne crédite aujourd'hui que les kills.
- **Incidence** : 95 % par transformation de Fisher. Fiabilité : corrélation split-half intra-fenêtre (parité du hash de la partie) corrigée par Spearman-Brown `2r/(1+r)`.

Commande reproductible (depuis le dépôt) :

```bash
cargo build --release
env WORK=/tmp/impact scripts/ratings-impact.sh
```

(Le script crée les liens durs des 1 000 premiers lots, calcule la base si elle n'existe pas, écrit les CSV dans `$WORK/out`, les graphiques PNG dans `docs/img` via Playwright. `WORK=/tmp/impact-base` réutilise une base déjà calculée ; `PINKWARD_BIN` évite de reconstruire ; voir `scripts/ratings-impact.sh`.)

## 1. Le WPA par minute est-il une bonne mesure d'impact individuel ?

### Stable d'une période à l'autre, contrairement au winrate

| rôle | joueurs | r WPA A/B | r WR A/B | fiabilité split-half WPA (SB) | fiabilité split-half WR (SB) |
|---|---:|---:|---:|---:|---:|
| TOP | 900 | **0,476** | 0,077 | 0,507 | 0,062 |
| JUNGLE | 1017 | **0,457** | 0,058 | 0,454 | 0,058 |
| MIDDLE | 1106 | **0,511** | 0,065 | 0,551 | 0,119 |
| BOTTOM | 1135 | **0,458** | 0,042 | 0,494 | 0,035 |
| UTILITY | 1063 | **0,533** | 0,038 | 0,563 | 0,039 |

Le WPA tient environ **0,5** d'une fenêtre à l'autre, dans tous les rôles, et sa fiabilité split-half est du même ordre (0,45–0,56) : c'est une propriété du joueur, pas du bruit d'une partie. Le winrate, sur des fenêtres de 10 à 30 parties, n'a presque aucune stabilité (0,04–0,08) : il est dominé par le bruit binomial et les coéquipiers. Le plafond binomial estimé dans l'étude précédente (~0,3–0,4 pour le winrate futur) est cohérent.

![Stabilité d'une fenêtre à l'autre](img/ratings-impact-stability.png)

### Indépendant de la qualité des coéquipiers

| rôle | r WPA / coéquipiers même partie | r WR / coéquipiers même partie | r WPA / coéquipiers autres parties | r WR / coéquipiers autres parties | r WPA dans le joueur / coéquipiers | r WR dans le joueur / coéquipiers | écart WPA forts−faibles | écart WR forts−faibles |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| TOP | +0,120 | +0,683 | −0,003 | +0,048 | −0,015 | +0,036 | −0,007 | +0,031 |
| JUNGLE | +0,384 | +0,688 | +0,001 | +0,043 | −0,017 | +0,030 | −0,011 | +0,029 |
| MIDDLE | +0,274 | +0,689 | −0,005 | +0,044 | −0,018 | +0,032 | −0,017 | +0,027 |
| BOTTOM | +0,305 | +0,693 | +0,001 | +0,052 | −0,014 | +0,040 | −0,010 | +0,034 |
| UTILITY | +0,398 | +0,714 | +0,004 | +0,053 | −0,009 | +0,039 | −0,002 | +0,036 |

La qualité d'un coéquipier est sa moyenne de WPA/M **hors la partie en cours** (leave-one-out), pour éviter que le résultat du match ne contamine les deux côtés. Le WPA du joueur n'en dépend **pas du tout** (r ≈ 0 ; dans le joueur, −0,01 à −0,02 ; écart forts−faibles −0,017 à −0,002 point/min) tandis que le winrate en dépend : +0,03 à +0,04 dans le joueur, +2,7 à +3,6 points de winrate entre coéquipiers forts et faibles.

Par quartile de qualité des coéquipiers (autres parties) :

| rôle | WPA q1 | q2 | q3 | q4 | WR q1 | q2 | q3 | q4 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| TOP | −0,067 | −0,069 | −0,065 | −0,072 | 0,467 | 0,496 | 0,513 | 0,528 |
| JUNGLE | +0,130 | +0,131 | +0,133 | +0,127 | 0,473 | 0,494 | 0,512 | 0,526 |
| MIDDLE | +0,034 | +0,031 | +0,026 | +0,023 | 0,472 | 0,498 | 0,511 | 0,525 |
| BOTTOM | −0,068 | −0,063 | −0,064 | −0,067 | 0,463 | 0,498 | 0,514 | 0,531 |
| UTILITY | −0,034 | −0,031 | −0,034 | −0,029 | 0,463 | 0,499 | 0,511 | 0,531 |

La corrélation « même partie » avec les coéquipiers (0,12–0,40) est plus forte que celle avec leurs autres parties (≈ 0), mais reste **très inférieure** à celle du winrate (0,68–0,71) : le WPA partage le contexte du match (rythme, durée, événements), pas le sort de l'équipe.

![Couplage aux coéquipiers](img/ratings-impact-teammates.png)

### Ce que le WPA capte et ce qu'il rate

Corrélations, sur les mêmes parties, entre le WPA/M et les autres métriques (orientées ; 197 000 lignes joueur-partie par rôle) :

| métrique | TOP | JUNGLE | MIDDLE | BOTTOM | UTILITY |
|---|---:|---:|---:|---:|---:|
| `gold_diff_15` | +0,76 | +0,66 | +0,73 | +0,72 | +0,61 |
| `lane_xp_diff_15` | +0,77 | +0,57 | +0,70 | +0,67 | +0,58 |
| `lane_cs_diff_15` | +0,55 | +0,41 | +0,44 | +0,50 | +0,34 |
| `kill_participation` | +0,48 | +0,38 | +0,47 | +0,47 | +0,37 |
| `fight_damage_per_min` | +0,44 | +0,41 | +0,47 | +0,45 | +0,17 |
| `fight_damage_share` | +0,38 | +0,35 | +0,40 | +0,41 | +0,06 |
| `surv_deaths` | +0,61 | +0,63 | +0,59 | +0,61 | +0,65 |
| `vis_wards_per_min` | +0,04 | +0,03 | −0,00 | +0,07 | +0,05 |
| `vis_control_wards` | +0,09 | +0,06 | +0,08 | +0,11 | +0,06 |
| `vis_wards_killed_per_min` | +0,09 | +0,05 | +0,14 | +0,12 | +0,04 |
| `obj_presence` | +0,14 | +0,06 | +0,09 | +0,21 | +0,10 |
| `fight_teamfight_win_rate` | +0,30 | +0,47 | +0,40 | +0,40 | +0,43 |

![Ce que le WPA corrèle](img/ratings-impact-misses.png)

- **Ce qu'il capte bien** : les écarts de lane (0,55–0,77), les dégâts (0,41–0,47 sauf UTILITY 0,17), la participation aux kills (0,37–0,48) et surtout la survie (0,59–0,65). Le WPA est en fait très corrélé aux écarts d'or/XP à 15 min parce que gagner sa lane amène des kills et évite les morts.
- **Ce qu'il rate** : **la vision** (0,00–0,14, malgré une stabilité très élevée de 0,77–0,93 : c'est une compétence réelle que le WPA ne voit pas), **les objectifs d'équipe** (`obj_presence` 0,06–0,21), et une partie du macro sans événement. Un support qui pose beaucoup de balises n'est pas récompensé par le WPA ; il faut continuer à pondérer la vision dans une note complète si on la veut polyvalente.
- **Biais par rôle** : les moyennes brutes de WPA/M diffèrent : JUNGLE **+0,129**, MIDDLE +0,028, UTILITY −0,033, BOTTOM −0,066, TOP −0,069 point/min. Ce n'est pas un bug du WPA mais la conséquence des kills/morts : le support gagne 3,8 pts/min de tueur et 11,4 d'assistants pour −16,1 de morts par partie, le TOP 10,4 + 3,0 pour −15,3, etc. Il faut donc toujours classer **en percentile dans le rôle** (ce que fait déjà le moteur et ce que font les notes) ; un nombre brut de WPA/M ne se compare pas entre rôles.
- **Composition des événements** : les kills pèsent 20,08 M pts de |WPA| (76 % du total), les plaques 3,93 M (15 %), les dragons 1,12 M, les barons 0,76 M, le reste < 0,4 M. Les **tours et hérauts ont un WPA moyen négatif** (−0,22 et −0,95 pt par événement) : les coefficients du modèle sont négatifs (`tower_diff` −0,007, `herald_diff` −0,06 en log-odds), par colinéarité avec les plaques (chaque tour en détruit 5 dans cette saison) et le reste de l'état. Cela ne touche **pas** le WPA des kills (seuls `kill_diff` et `kill_diff_m` changent entre l'avant et l'après d'un kill), mais cela rend le WPA des tours inutilisable tel quel.

![Valeur absolue du WPA par type d'événement](img/ratings-impact-events.png)

## 2. Améliorer l'attribution ? Mesures et décision

Toutes les variantes ont été mesurées sur la même coupure, jugées sur la moitié 1 : stabilité (corrélation fenêtre A / fenêtre B de la moyenne par joueur et rôle) et corrélation avec le winrate futur. Les variantes « non-kill » ajoutent les événements aujourd'hui non attribués à `wp_credit` (plaques, tours, inhibiteurs, dragons, héraut, baron, elder, grubs).

| variante | stabilité (moyenne 5 rôles) | r winrate futur (moyenne 5 rôles) |
|---|---:|---:|
| **actuel** (kills ; tueur 0,5, assistants 0,5, victime −1) | **0,487** | **0,113** |
| victime −0,5 au lieu de −1 | 0,446 | 0,127 |
| victime −0,75 | 0,458 | 0,122 |
| tueur 0,35 / assistants 0,65 | 0,484 | 0,111 |
| tueur 0,65 / assistants 0,35 | 0,495 | 0,113 |
| parts égales entre tueur et assistants | 0,485 | 0,113 |
| sans pénalité de mort | 0,557 | 0,109 |
| + non-kill à l'acteur seul | 0,441 | 0,109 |
| + non-kill à l'acteur et aux assistants (comme un kill) | 0,447 | 0,112 |
| + non-kill partagé à parts égales dans l'équipe (1/5) | 0,448 | 0,111 |

Détail par rôle : `$WORK/out/attribution.csv` (par exemple la stabilité BOTTOM passe de 0,458 à 0,344 pour victime −0,5, et de 0,458 à 0,400 avec les non-kills ; UTILITY de 0,533 à 0,435 et 0,531).

Lecture :

- **Partage tueur/assistants** : aucune variante n'est clairement meilleure ; le tueur à 0,65 améliore un peu la stabilité en UTILITY (0,561) mais baisse la prédiction du winrate futur dans presque tous les rôles ; tueur à 0,35 l'inverse. La règle 0,5/0,5 actuelle est un bon compromis.
- **Pénalité de mort** : la réduire à 0,5 améliore le winrate futur moyen (+0,127) mais **effondre la stabilité** en BOTTOM (0,344) et UTILITY (0,435) : c'est un échange, pas un gain net. Supprimer la pénalité augmente la stabilité (0,557) mais retire l'information « mourir coûte » et n'améliore pas la prédiction du winrate futur (0,109 contre 0,113) ; ce n'est pas une mesure d'impact complète.
- **Événements non attribués** : ils dégradent la stabilité dans tous les rôles (0,441–0,448 contre 0,487) et n'améliorent pas le winrate futur. Les plaques, qui représentent 15 % de la valeur absolue du WPA, n'ont pas d'assistant et 32 % n'ont pas d'acteur ; les objectifs sont des événements d'équipe ; le tour et le héraut ont un WPA négatif (cf. ci-dessus). Les rattacher à un joueur ajoute du bruit d'équipe et de l'arbitraire (qui a le dernier coup sur un baron ?).

**Décision : aucun changement de `transforms/wp/` ni de `metrics/wp_*.sql`.** Toutes les variantes mesurées sont soit moins stables, soit moins prédictives, soit conceptuellement incomplètes (sans la mort). On garde le WPA des kills comme cible fiable et indépendante de l'équipe, et on laisse la vision, la lane, les dégâts et les objectifs aux métriques dédiées (qui existent déjà) plutôt que de les forcer dans le WPA. `ratings/*.toml` n'est pas modifié non plus.

## 3. Revalider les notes contre le WPA futur

Notes recalculées sur la fenêtre A (percentiles de la fenêtre, formule du moteur, rétrécissement `k = 5`), jugées sur la moitié 1 contre le WPA/M moyen de la fenêtre B (même rôle). Entre parenthèses : corrélation avec le winrate futur de B.

| rôle | joueurs | WPA passé (A→B) | `overall` | `laning` | `wpa_only` | `imp_auto` | `imp_auto_stab` |
|---|---:|---:|---|---|---|---|---|
| TOP | 411 | +0,495 | +0,422 (+0,190) | +0,362 (+0,177) | **+0,489** (+0,153) | +0,492 (+0,151) | +0,490 (+0,150) |
| JUNGLE | 516 | +0,481 | +0,405 (+0,213) | +0,244 (+0,149) | **+0,476** (+0,216) | +0,453 (+0,227) | +0,436 (+0,222) |
| MIDDLE | 569 | +0,526 | +0,472 (+0,258) | +0,363 (+0,207) | +0,529 (+0,213) | **+0,541** (+0,239) | +0,537 (+0,232) |
| BOTTOM | 548 | +0,462 | +0,329 (+0,096) | +0,228 (+0,067) | +0,449 (+0,040) | +0,483 (+0,007) | **+0,484** (−0,005) |
| UTILITY | 524 | +0,534 | +0,392 (+0,132) | +0,377 (+0,155) | +0,540 (+0,128) | +0,549 (+0,117) | **+0,554** (+0,115) |
| **tous (z par rôle)** | **2568** | **+0,609** | +0,364 (+0,180) | +0,277 (+0,151) | +0,459 (+0,150) | +0,465 (+0,144) | +0,461 (+0,136) |

`wpa_only` = note ne contenant que `wp_wpa_per_min` (percentile dans le rôle, rétrécissement `k = 5` vers 50) : c'est la « note impact » directement le WPA lissé. `imp_auto` et `imp_auto_stab` sont des poids dérivés **uniquement sur la moitié 0** : `r_WPA_futur` ou `r_WPA_futur × stabilité`, gardés si positifs dans les deux plis et au-dessus de `2,6 / sqrt(n)`, normalisés pour que le maximum vaille 3 (même règle que l'étude winrate).

![Notes contre WPA futur](img/ratings-impact-ratings-wpa.png)

![Notes contre winrate futur](img/ratings-impact-ratings-wr.png)

### Ce que les chiffres disent

- **`overall` prédit le WPA futur (+0,33 à +0,47) mais moins bien que le WPA passé lui-même (+0,46 à +0,53)**. Ses poids non-WPA (vision en UTILITY, `fight_teamfight_win_rate` partout, une partie des dégâts et des objectifs en JUNGLE) diluent la prédiction de l'impact. Contrôlé par le WPA passé, `overall` n'ajoute presque rien : corrélation partielle +0,014 (TOP), −0,016 (JUNGLE), +0,051 (MIDDLE), −0,071 (BOTTOM), +0,049 (UTILITY). `laning` est encore plus loin du WPA futur.
- **La note impact directe (`wpa_only`) est très proche du WPA passé** : elle prédit le WPA futur à +0,45–0,54, mieux que `overall` dans tous les rôles. Le rétrécissement change peu : `k = 5` donne 0,489 / 0,476 / 0,529 / 0,449 / 0,540 (TOP→UTILITY), `k = 10` 0,491 / 0,476 / 0,532 / 0,451 / 0,538, `k = 20` 0,488 / 0,472 / 0,531 / 0,451 / 0,533, `k = 40` 0,478 / 0,462 / 0,524 / 0,448 / 0,521. Un `k` autour de 10 est un peu meilleur en TOP/MIDDLE/BOTTOM, négligeable ailleurs ; le `k = 5` du moteur convient. En revanche cette note prédit moins le winrate futur que `overall` (BOTTOM 0,040 contre 0,096, TOP 0,153 contre 0,190, UTILITY 0,128 contre 0,132) : c'est normal, elle mesure autre chose.
- **Les poids dérivés sur l'impact (`imp_auto`, `imp_auto_stab`) battent `overall` sur le WPA futur dans les cinq rôles** (+0,44–0,56 contre +0,33–0,47) et **ajoutent un signal net au WPA passé** : corrélation partielle avec le WPA futur, WPA passé contrôlé : TOP +0,122/+0,127, JUNGLE +0,059/+0,037, MIDDLE +0,193/+0,195, BOTTOM +0,199/+0,220, UTILITY +0,227/+0,245 (`imp_auto`/`imp_auto_stab`). C'est le signe qu'ils capturent des dimensions de l'impact futur que le seul WPA passé ne contient pas (lane, survie, participation).
- **Mais ils perdent du winrate**, surtout en BOTTOM : `imp_auto_stab` y tombe à −0,005 contre +0,096 pour `overall`. En MIDDLE et JUNGLE ils font mieux ou presque aussi bien que `overall` (+0,232 contre +0,258 ; +0,222 contre +0,213), en TOP et UTILITY un peu moins (+0,150 contre +0,190 ; +0,115 contre +0,132). La divergence BOTTOM est réelle : dans ce rôle, `surv_deaths` prédit fortement le WPA futur (+0,47, corrélé positivement au WPA) mais **négativement/nullement le winrate futur** (−0,009), tandis que les dégâts par minute prédisent le winrate futur (+0,10) mais pas le WPA futur (−0,02). Un ADC qui meurt moins a un meilleur WPA futur mais pas un meilleur winrate futur — la cible « impact » et la cible « gagner » ne sont pas la même chose. À choisir, ou garder les deux notes.

### Quelles métriques prédisent l'impact futur, lesquelles sont du bruit

Pour chaque rôle, corrélation du percentile en fenêtre A avec le WPA/M futur (moyennes des plis ; fenêtre B) et stabilité :

| famille (métriques) | r WPA futur par rôle (TOP / JUNGLE / MIDDLE / BOTTOM / UTILITY) | lecture |
|---|---|---|
| `wp_wpa_per_min` | +0,46 / +0,46 / +0,51 / +0,44 / +0,53 | la base, stable (0,44–0,54) |
| `surv_deaths`, `surv_dead_time_share`, `surv_life_length`, `surv_deaths_per_min_*` | +0,31–0,53 selon rôle (BOTTOM 0,47, UTILITY 0,53) | très fort pour le WPA, très stable (0,62–0,70) ; bruit pour le winrate en BOTTOM |
| `lane_ka_diff_15`, `lane_xp_diff_15`, `gold_diff_15` | +0,24–0,38 (lane_ka), +0,09–0,34 | le lane précède l'impact ; stabilité 0,38–0,55 |
| `kill_participation`, `kill_damage_participation` | +0,15–0,30 | participer aux kills ; stable (0,44–0,53) |
| `fight_duel_win_rate` | +0,20–0,40 | utile mais stabilité moyenne (0,22–0,49) |
| `fight_damage_per_min` | +0,10 / +0,10 / +0,16 / −0,02 / −0,04 | prédit le winrate, pas l'impact en BOTTOM/UTILITY |
| `vis_wards_per_min`, `vis_control_wards`, `vis_wards_killed_per_min` | ≈ 0 (−0,07 à +0,08) | **bruit pour le WPA futur**, très stable (0,77–0,93) : décrit le rôle, pas l'impact futur |
| `obj_presence`, `obj_dragon_presence`, `obj_team_*` | ≈ 0 (−0,03 à +0,10) | bruit pour l'impact futur |
| `fight_teamfight_win_rate` | +0,08–0,15 | faible, instable (0,05–0,09) : conséquence du résultat d'équipe |

![Métriques et WPA futur](img/ratings-impact-future.png)

### Poids proposés (sans toucher à `ratings/*.toml`)

**Poids automatiques d'impact** (`imp_auto_stab`, dérivés sur la moitié 0 ; les 12 premiers par rôle, le reste dans `$WORK/out/weights.csv`) :

- **TOP** : `surv_deaths` 3, `surv_dead_time_share` 2,82, `surv_solo_deaths` 2,82, `surv_deaths_per_min_early` 2,76, `wp_wpa_per_min` 2,58, `surv_deaths_per_min_mid` 2,37, `surv_life_length` 2,32, `fight_duel_win_rate` 2,2, `lane_xp_diff_15` 1,96, `gold_diff_15` 1,76, `lane_ka_diff_15` 1,75, `lane_cs_diff_15` 1,41.
- **JUNGLE** : `wp_wpa_per_min` 3, `eco_gold_share` 2,78, `kill_participation` 2,25, `kill_damage_per_min` 2,22, `surv_deaths_per_min_early` 2,13, `gold_diff_15` 2,1, `surv_deaths` 2,04, `fight_damage_share` 1,9, `kill_damage_participation` 1,88, `surv_deaths_per_min_mid` 1,83, `kill_damage_share` 1,82, `lane_solo_kills` 1,78.
- **MIDDLE** : `surv_dead_time_share` 3, `surv_deaths` 2,91, `surv_deaths_per_min_mid` 2,77, `surv_life_length` 2,61, `surv_deaths_per_min_early` 2,5, `wp_wpa_per_min` 2,48, `surv_solo_deaths` 2,18, `fight_duel_win_rate` 1,63, `surv_tower_deaths` 1,6, `lane_ka_diff_15` 1,58, `surv_gank_deaths` 1,51, `obj_deaths_before_obj` 1,46.
- **BOTTOM** : `surv_dead_time_share` 3, `surv_deaths` 2,95, `surv_deaths_per_min_early` 2,79, `surv_life_length` 2,67, `surv_deaths_per_min_mid` 2,5, `wp_wpa_per_min` 1,77, `surv_solo_deaths` 1,44, `fight_teamfight_survival` 1,2, `obj_deaths_before_obj` 1,2, `lane_cs_15` 1,19, `vis_wards_per_min_early` 1,03, `cs_per_min_10` 0,97.
- **UTILITY** : `surv_deaths` 3, `surv_dead_time_share` 2,94, `surv_deaths_per_min_early` 2,91, `surv_life_length` 2,74, `surv_deaths_per_min_mid` 2,63, `wp_wpa_per_min` 2,28, `surv_gank_deaths` 1,85, `fight_teamfight_survival` 1,68, `surv_deaths_per_min_late` 1,44, `obj_deaths_before_obj` 1,33, `surv_solo_deaths` 1,28, `fight_kp_late` 0,99.

Ces poids sont **très redondants** (plusieurs métriques de survie mesurent presque la même chose sur quelques parties) : c'est la limite de la règle automatique déjà vue dans l'étude winrate. Proposition raisonnée plus courte, si l’on veut une note d'impact lisible (à mesurer avant adoption) :

- **TOP** : `wp_wpa_per_min` 3, `surv_deaths` 2,5, `lane_xp_diff_15` 2, `lane_ka_diff_15` 2, `gold_diff_15` 1,5, `kill_participation` 1,5, `fight_damage_per_min` 1, `surv_dead_time_share` 1.
- **JUNGLE** : `wp_wpa_per_min` 3, `kill_participation` 2,5, `gold_diff_15` 2, `surv_deaths` 2, `kill_damage_per_min` 1,5, `lane_ka_diff_15` 1,5, `fight_kp_early` 1,5, `fight_damage_share` 1,5.
- **MIDDLE** : `wp_wpa_per_min` 3, `surv_deaths` 2,5, `lane_xp_diff_15` 2, `lane_ka_diff_15` 2, `gold_diff_15` 1,5, `kill_participation` 1,5, `fight_damage_per_min` 1.
- **BOTTOM** : `surv_deaths` 3, `wp_wpa_per_min` 2,5, `lane_xp_diff_15` 1,5, `gold_diff_15` 1,5, `lane_ka_diff_15` 1, `kill_participation` 1, `surv_dead_time_share` 1.
- **UTILITY** : `surv_deaths` 3, `wp_wpa_per_min` 2,5, `kill_participation` 2, `fight_teamfight_survival` 1,5, `lane_ka_diff_15` 1,5, `surv_life_length` 1,5, `surv_gank_deaths` 1, `fight_kp_mid` 1.

Deux garde-fous avant d'appliquer ces poids :

1. **Une note d'impact n'est pas une note de winrate** : en BOTTOM elle échange ~0,10 de corrélation au winrate futur contre ~0,15 de corrélation au WPA futur. Si `overall` doit rester la note de référence pour gagner, mieux vaut garder `overall` (en retirant `fight_teamfight_win_rate`, `obj_presence`/`obj_dragon_presence` en JUNGLE) et proposer la note impact comme note séparée (fichier `impact.toml`), ou une moyenne des deux notes.
2. La note `wpa_only` (poids unique `wp_wpa_per_min = 1`) est déjà disponible sans nouveau fichier si on veut une note « impact » minimale et très stable ; avec un `k` de 10, elle est légèrement meilleure qu'à 5 en TOP/MIDDLE/BOTTOM. La vision reste à zéro dans une note d'impact stricte ; elle garde sa place dans les notes orientées winrate.

## Fichiers et reproductibilité

- `scripts/ratings-impact.sh` : prépare la base (liens durs des 1 000 premiers lots, transform), écrit les vues `wp_states`/`wp_events` depuis `transforms/wp/`, lance le SQL, le résumé Python et les PNG Playwright.
- `scripts/ratings-impact.sql` : cibles WPA et winrate, stabilité, fiabilité split-half, coéquipiers, corrélations métriques, événements, poids automatiques, variantes d'attribution.
- `scripts/ratings-impact.py` : tableaux du rapport et `charts.html` (SVG inline).
- `scripts/ratings-impact-charts.mjs` : capture de `charts.html` en PNG par Playwright (`cd web && node …`).
- `docs/img/ratings-impact-{stability,teammates,events,misses,future,ratings-wpa,ratings-wr}.png`.
- Aucun changement dans `transforms/wp/`, `metrics/wp_*.sql`, `ratings/*.toml` ni dans le Rust. Pas de commit.

### Doutes et ce qui reste

- **Jeu de données** : premiers 1 000 lots de la collecte (histoires complètes des premiers joueurs lus, fin de fenêtre tronquée pour les derniers) ; la coupure à 12 jours laisse 411 à 569 joueurs jugés par rôle sur la moitié 1, soit des IC de ±0,05–0,08 sur les corrélations de métriques. Une validation sur un tirage aléatoire de lots ou la collecte complète confirmerait les chiffres.
- **WPA et objectifs/tours** : le coefficient négatif de `tower_diff` et `herald_diff` du modèle (colinéarité avec les plaques) est un défaut du modèle de probabilité de victoire, sans effet sur le WPA des kills (seuls les termes de kill changent entre avant/après un kill) mais il faudrait le corriger avant de créditer un jour les tours. Je n'y ai pas touché pour ne pas modifier la cible et les notes en même temps.
- **Attribution** : je n'ai pas testé de partage pondéré par les dégâts de `riot_kill_damage` (données d'événement disponibles) ni de crédit aux « présents » sur les objectifs ; les variantes testées (tueur/assistants/victime, acteur/assistants/équipe pour les non-kills) ne sont pas nettes.
- **Poids automatiques** : dérivés sur une seule moitié et sélectionnés sur un seuil ; les nombreuses métriques de survie sont redondantes. Un ridge sur les percentiles ou une pénalité de redondance serait la suite propre, comme dans l'étude winrate.
- **BOTTOM** : la divergence WPA/winrate y est frappante (survie contre dégâts) ; c'est le rôle où le choix de cible change le plus le classement (corrélation de rang `overall`/`imp_auto_stab` 0,57 contre 0,84–0,86 en TOP/JUNGLE/MIDDLE).
