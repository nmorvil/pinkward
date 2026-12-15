// The rating tiles of a player (sheet and comparison): the score, and on hover what it is made of.
import type { Html } from "@effect/ui/html"
import type { ApiMetric, ApiPlayerDetail, ApiRatingInfo, ChampionNames } from "../data/api.ts"
import { championDisplayName } from "../data/api.ts"
import { defaultRating, ratingOn, ratingParts } from "../data/derive.ts"
import { num, t } from "../i18n/index.ts"
import { RatingBreakdown, StatTile } from "../ui/index.ts"

/** One tile per rating the player has, the default one first. With a champion, the rating on that champion. */
export const RatingTiles = <M>(h: Html.H<M>, o: {
  readonly d: ApiPlayerDetail
  readonly champion: string
  readonly ratings: ReadonlyArray<ApiRatingInfo>
  readonly catalog: ReadonlyArray<ApiMetric>
  readonly key: string
  readonly championNames: ChampionNames
}) => {
  const first = defaultRating(o.ratings)
  const infos = [...o.ratings].sort((a, b) => Number(b.rating === first) - Number(a.rating === first))
  return infos.flatMap((info) => {
    const r = ratingOn(o.d.ratings, info.rating, o.champion)
    if (r === undefined) return []
    const role = o.d.role ?? o.d.main_role
    return [StatTile(h, {
      key: `${o.key}-rating-${info.rating}`,
      label: info.label,
      value: num(r.score, 0),
      pct: r.score,
      note: t("player.stat.ratingNote", { games: num(r.games) }),
      pop: [RatingBreakdown(h, {
        title: info.label,
        ...(o.champion === ""
          ? {}
          : { text: t("player.rating.onChampion", { champion: championDisplayName(o.champion, o.championNames) }) }),
        rows: ratingParts(info, role, o.catalog, o.d.metrics).map((p) => ({
          key: p.metric,
          label: p.label,
          share: p.share,
          pct: p.pct
        }))
      })]
    })]
  })
}
