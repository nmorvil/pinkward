import { num, t } from "../i18n/index.ts"
import type { Column } from "../ui/DataTable.ts"
import { ChampionIcon, KDA, PlayerCell, RankBadge, WinLossStrip } from "../ui/Lol.ts"
import { PercentileCell } from "../ui/Percentile.ts"
import type { Player } from "./data.ts"

const PCT: ReadonlyArray<{ readonly label: string; readonly group: string }> = [
  { label: t("kit.pct.cs10"), group: t("kit.overlay.earlyGame") },
  { label: t("kit.metric.gold10"), group: t("kit.overlay.earlyGame") },
  { label: t("kit.metric.xp10"), group: t("kit.overlay.earlyGame") },
  { label: t("kit.pct.firstBlood"), group: t("kit.overlay.earlyGame") },
  { label: t("kit.col.dmg"), group: t("kit.overlay.combat") },
  { label: t("kit.metric.kp"), group: t("kit.overlay.combat") },
  { label: t("kit.pct.deaths"), group: t("kit.overlay.combat") },
  { label: t("kit.pct.vision"), group: t("kit.overlay.combat") }
]

/** The scouting table columns: player, rank, volume, then the grouped percentiles, then the results. */
export const scoutingColumns: ReadonlyArray<Column<Player>> = [
  {
    key: "player",
    label: t("kit.col.player"),
    width: 232,
    value: (r) => r.name.toLowerCase(),
    render: (h, r) => PlayerCell(h, r)
  },
  {
    key: "rank",
    label: t("kit.field.rank"),
    width: 100,
    value: (r) => r.rankScore,
    descFirst: true,
    render: (h, r) => RankBadge(h, r)
  },
  {
    key: "games",
    label: t("kit.filter.nameGames"),
    width: 96,
    align: "right",
    value: (r) => r.games,
    descFirst: true,
    render: (_h, r) => String(r.games)
  },
  {
    key: "wr",
    label: t("kit.filter.nameWr"),
    width: 104,
    align: "right",
    value: (r) => r.winrate,
    descFirst: true,
    render: (_h, r) => `${num(r.winrate, 1)}${t("kit.unit.percent")}`
  },
  {
    key: "champs",
    label: t("kit.tab.champions"),
    width: 112,
    render: (h, r) => h.span.class("ui-champ-row").children(r.champs.map((c) => ChampionIcon(h, { ...c, size: 20 })))
  },
  ...PCT.map((p, i): Column<Player> => ({
    key: `pct${i}`,
    label: p.label,
    group: p.group,
    width: 128,
    align: "right",
    value: (r) => r.pct[i] ?? null,
    descFirst: true,
    render: (h, r) => PercentileCell(h, r.pct[i] ?? null)
  })),
  {
    key: "kda",
    label: t("kit.col.kda"),
    group: t("kit.overlay.results"),
    width: 176,
    value: (r) => r.kdaRatio,
    descFirst: true,
    render: (h, r) => KDA(h, r)
  },
  {
    key: "last",
    label: t("kit.col.last5"),
    group: t("kit.overlay.results"),
    width: 136,
    render: (h, r) => WinLossStrip(h, r.last)
  }
]
