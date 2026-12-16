// League of Legends data: role, champion, rank, player, win or loss, KDA.
import type { Html } from "@effect/ui/html"
import { InitialMark, type Mark, tok } from "./chart/index.ts"
import { CRESTS } from "./rankCrests.ts"
import "./Lol.css"
import { num, t } from "../i18n/index.ts"

export type Role = "TOP" | "JUNGLE" | "MID" | "BOT" | "SUPPORT"
// `label` is a getter: read at render time, it follows the language chosen at startup.
export const ROLES: ReadonlyArray<{ readonly role: Role; readonly label: string }> = [
  {
    role: "TOP",
    get label() {
      return t("role.top")
    }
  },
  {
    role: "JUNGLE",
    get label() {
      return t("role.jungle")
    }
  },
  {
    role: "MID",
    get label() {
      return t("role.mid")
    }
  },
  {
    role: "BOT",
    get label() {
      return t("role.bot")
    }
  },
  {
    role: "SUPPORT",
    get label() {
      return t("role.support")
    }
  }
]
export const roleLabel = (role: Role) => ROLES.find((r) => r.role === role)?.label ?? role

// The official League position icons (CommunityDragon, position-*.svg), inlined:
// no request at runtime. Monochrome (`currentColor`): the main stroke is solid, the decor
// (the card edges) is dimmed. 34 grid.
const ROLE_SHAPES: Record<Role, { readonly main: ReadonlyArray<string>; readonly dim: ReadonlyArray<string> }> = {
  TOP: {
    dim: ["M21 14H14v7h7V14Zm5-3V26L11.014 26l-4 4H30V7.016Z"],
    main: ["M4 4L4.003 28.045L9 23L9 9L23 9L28.045 4.003Z"]
  },
  JUNGLE: {
    dim: [],
    main: [
      "M25 3c-2.128 3.3-5.147 6.851-6.966 11.469A42.373 42.373 0 0 1 20 20a27.7 27.7 0 0 1 1-3C21 12.023 22.856 8.277 25 3ZM13 20c-1.488-4.487-4.76-6.966-9-9 3.868 3.136 4.422 7.52 5 12l3.743 3.312C14.215 27.917 16.527 30.451 17 31c4.555-9.445-3.366-20.8-8-28 2.67 6.573 4.717 10.342 4 17Zm8 5a15.271 15.271 0 0 1 0 2l4-4c.578-4.48 1.132-8.864 5-12-5.288 2.537-7.866 7.854-9 14Z"
    ]
  },
  MID: {
    dim: ["M30 12.968l-4.008 4L26 26H17l-4 4H30ZM16.979 8L21 4H4V20.977L8 17 8 8h8.981Z"],
    main: ["M25 4L4 25L4 30L9 30L30 9L30 4Z"]
  },
  BOT: {
    dim: ["M13 20h7V13H13v7ZM4 4V26.984l3.955-4L8 8 22.986 8l4-4H4Z"],
    main: ["M29.997 5.955L25 11L25 25L11 25L5.955 29.997L30 30Z"]
  },
  SUPPORT: {
    dim: [],
    main: [
      "M26 13c3.535 0 8-4 8-4H23l-3 3 2 7 5-2-3-4h2ZM22 5L20.827 3H13.062L12 5l5 6Zm-5 9-1-1L13 28l4 3 4-3L18 13ZM11 9H0s4.465 4 8 4h2L7 17l5 2 2-7Z"
    ]
  }
}

/** A role's path as a nestable `<svg>` (cards to export: `x`, `y`, `size` in parent units). */
export const RoleGlyph = <M>(
  h: Html.H<M>,
  role: Role,
  o: { readonly size?: number; readonly x?: number; readonly y?: number } = {}
) => {
  const shape = ROLE_SHAPES[role]
  const svg = h.el("svg").attr("viewBox", "0 0 34 34").attr("width", String(o.size ?? 16)).attr(
    "height",
    String(o.size ?? 16)
  ).attr("fill", "currentColor").attr("aria-hidden", "true")
  return (o.x === undefined ? svg : svg.attr("x", String(o.x)).attr("y", String(o.y ?? 0))).children(
    shape.dim.map((d, i) => h.el("path").key(`d${i}`).attr("d", d).attr("fill-rule", "evenodd").attr("opacity", "0.5")),
    shape.main.map((d, i) => h.el("path").key(`m${i}`).attr("d", d).attr("fill-rule", "evenodd"))
  )
}

/** A role's icon. */
export const RoleIcon = <M>(
  h: Html.H<M>,
  role: Role,
  o: { readonly size?: number; readonly showLabel?: boolean } = {}
) =>
  h.span.class("ui-role").attr("role", "img").attr("aria-label", roleLabel(role)).attr("title", roleLabel(role))
    .children(
      RoleGlyph(h, role, { size: o.size ?? 16 }),
      o.showLabel === true && h.span.class("ui-role-label").children(roleLabel(role))
    )

/** The URL of a champion's icon (CommunityDragon). */
export const championIconUrl = (id: number) =>
  `https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global/default/v1/champion-icons/${id}.png`

/** A champion's icon (fixed-size square, lazy-loaded, initials underneath while loading). */
export const ChampionIcon = <M>(
  h: Html.H<M>,
  o: { readonly id: number; readonly name: string; readonly size?: number }
) => {
  const size = o.size ?? 20
  return h.span.class("ui-champ").style({ width: `${size}px`, height: `${size}px` }).attr("title", o.name).children(
    h.span.class("ui-champ-fallback").attr("aria-hidden", "true").children(o.name.slice(0, 2)),
    h.img.attr("src", championIconUrl(o.id)).attr("alt", o.name).attr("width", String(size)).attr(
      "height",
      String(size)
    )
      .attr("loading", "lazy").attr("decoding", "async")
  )
}

export type Tier =
  | "CHALLENGER"
  | "GRANDMASTER"
  | "MASTER"
  | "DIAMOND"
  | "EMERALD"
  | "PLATINUM"
  | "GOLD"
  | "SILVER"
  | "BRONZE"
  | "IRON"
const TIER_SHORT: Record<Tier, string> = {
  CHALLENGER: "CHALL",
  GRANDMASTER: "GM",
  MASTER: "M",
  DIAMOND: "D",
  EMERALD: "E",
  PLATINUM: "P",
  GOLD: "G",
  SILVER: "S",
  BRONZE: "B",
  IRON: "I"
}
const TOP_TIERS: ReadonlyArray<Tier> = ["CHALLENGER", "GRANDMASTER", "MASTER"]

/** Master and above: no divisions, the LP say more than the tier. */
export const isTopTier = (tier: Tier) => TOP_TIERS.includes(tier)

/** The abbreviated rank: CHALL, GM, M, D1, E2... */
export const rankLabel = (tier: Tier, division?: 1 | 2 | 3 | 4) =>
  TOP_TIERS.includes(tier) || division === undefined ? TIER_SHORT[tier] : `${TIER_SHORT[tier]}${division}`

/** The URL of a tier's emblem, served locally (`public/ranks/`). */
export const emblemUrl = (tier: Tier) => `${import.meta.env.BASE_URL}ranks/emblem-${tier.toLowerCase()}.webp`

/** The official crest is the inline mini SVG when small, the emblem (local image) from `--crest-emblem-min`. */
const useEmblem = (size: number) => size >= tok("--crest-emblem-min")

const crestPaths = <M>(h: Html.H<M>, tier: Tier) =>
  CRESTS[tier.toLowerCase()]!.paths.map(([d, fill], i) =>
    h.el("path").key(String(i)).attr("d", d).attr("fill", fill).attr("fill-rule", "evenodd")
  )
const ratioOf = (viewBox: string) => {
  const [, , w, ht] = viewBox.split(" ").map(Number) as [number, number, number, number]
  return w / ht
}
const WIDEST_CREST = Math.max(...Object.values(CRESTS).map((c) => ratioOf(c.viewBox)))
const crestRatio = (tier: Tier) => {
  const [, , w, ht] = CRESTS[tier.toLowerCase()]!.viewBox.split(" ").map(Number) as [number, number, number, number]
  return w / ht
}

/** A tier's crest. `size`: the height in px; the drawing (mini or emblem) follows the size. */
export const RankCrest = <M>(h: Html.H<M>, tier: Tier, o: { readonly size?: number } = {}) => {
  const size = o.size ?? tok("--crest-size")
  return useEmblem(size)
    ? h.img.class("ui-crest emblem").attr("src", emblemUrl(tier)).attr("alt", "").attr("width", String(size)).attr(
      "height",
      String(size)
    )
    : h.el("svg").attr("class", "ui-crest").attr("viewBox", CRESTS[tier.toLowerCase()]!.viewBox).attr(
      "width",
      String(Math.round(size * crestRatio(tier)))
    ).attr("height", String(size)).attr("aria-hidden", "true").children(crestPaths(h, tier))
}

/** The crest placed in an SVG (card to export) at `x`, `y`. */
export const RankCrestSvg = <M>(
  h: Html.H<M>,
  tier: Tier,
  o: { readonly x: number; readonly y: number; readonly size: number }
) =>
  useEmblem(o.size)
    ? h.el("image").attr("href", emblemUrl(tier)).attr("x", String(o.x)).attr("y", String(o.y)).attr(
      "width",
      String(o.size)
    ).attr("height", String(o.size))
    : h.el("svg").attr("viewBox", CRESTS[tier.toLowerCase()]!.viewBox).attr("x", String(o.x)).attr("y", String(o.y))
      .attr("width", String(Math.round(o.size * crestRatio(tier)))).attr("height", String(o.size)).children(
        crestPaths(h, tier)
      )

/** The rank text: "D2 98 LP"; from Master up the LP lead ("2 337 LP" with a small "GM"). */
export const RankLabel = <M>(
  h: Html.H<M>,
  o: { readonly tier: Tier; readonly division?: 1 | 2 | 3 | 4; readonly lp: number }
) =>
  h.span.class(
    `ui-rank-label ${TOP_TIERS.includes(o.tier) ? "top" : o.tier === "DIAMOND" || o.tier === "EMERALD" ? "high" : ""}`
  ).attr("title", `${rankLabel(o.tier, o.division)}, ${t("rank.lp", { lp: num(o.lp) })}`)
    .children(
      ...(isTopTier(o.tier)
        ? [
          h.span.class("ui-rank-tier").children(rankLabel(o.tier, o.division)),
          h.b.children(t("rank.lp", { lp: num(o.lp) }))
        ]
        : [
          h.b.children(rankLabel(o.tier, o.division)),
          h.span.class("ui-rank-lp").children(t("rank.lp", { lp: num(o.lp) }))
        ])
    )

/** A tier to switch on or off (a rank filter): its crest and its name, `.on("click", M)` set by the page. */
export const TierToggle = <M>(
  h: Html.H<M>,
  o: { readonly tier: Tier; readonly label: string; readonly pressed: boolean }
) =>
  h.button.attr("type", "button").class("ui-btn secondary sm ui-tier-toggle")
    .attr("aria-pressed", o.pressed ? "true" : "false")
    .children(RankCrest(h, o.tier, { size: 14 }), h.span.class("ui-btn-label").children(o.label))

/** The rank: crest and text. `size` sets the crest; `label: false` hides the text. Else `RankCrest`, `RankLabel`. */
export const RankBadge = <M>(
  h: Html.H<M>,
  o: {
    readonly tier: Tier
    readonly division?: 1 | 2 | 3 | 4
    readonly lp: number
    readonly size?: number
    readonly label?: boolean
  }
) =>
  h.span.class("ui-rank").children(
    // The crests differ in width: a box as wide as the widest keeps the texts of a column aligned.
    h.span.class("ui-rank-crest").attr(
      "style",
      `width:${Math.round((o.size ?? tok("--crest-size")) * WIDEST_CREST)}px`
    ).children(RankCrest(h, o.tier, o.size === undefined ? {} : { size: o.size })),
    o.label !== false && RankLabel(h, o)
  )

/** A champion's crest, as a chart mark: `championOf(datum)` gives its id (otherwise the initial). */
export const ChampionMark = <D extends { readonly label: string }>(
  championOf: (datum: D) => { readonly id: number; readonly name: string } | undefined
): Mark<D> =>
(h, at, d, s) => {
  const c = championOf(d)
  const size = s.size * 2
  return c === undefined
    ? InitialMark(h, at, d, s)
    : h.el("g").attr("class", `ui-mark-champion ${s.highlight ? "hi" : "muted"}${s.active ? " on" : ""}`).children(
      h.el("rect").attr("class", "bg").attr("x", String(at.x - size / 2)).attr("y", String(at.y - size / 2)).attr(
        "width",
        String(size)
      ).attr("height", String(size)),
      h.el("image").attr("href", championIconUrl(c.id)).attr("x", String(at.x - size / 2)).attr(
        "y",
        String(at.y - size / 2)
      ).attr("width", String(size)).attr("height", String(size)).attr("preserveAspectRatio", "xMidYMid slice"),
      h.el("rect").attr("class", "ring").attr("x", String(at.x - size / 2)).attr("y", String(at.y - size / 2)).attr(
        "width",
        String(size)
      ).attr("height", String(size))
    )
}

/** The player: crest (`tier`), role icon, Riot ID, discreet tag. */
export const PlayerCell = <M>(
  h: Html.H<M>,
  o: {
    readonly name: string
    readonly tag: string
    readonly role?: Role
    readonly tier?: Tier
    /** A second line under the name (role and rank on a phone). Compose it with `ui-phone-only` to show it there only. */
    readonly sub?: unknown
  }
) => {
  const line = h.span.class("ui-player").children(
    o.tier !== undefined && RankCrest(h, o.tier),
    o.role !== undefined && RoleIcon(h, o.role),
    h.span.class("ui-player-name").children(o.name),
    h.span.class("ui-player-tag").children(`#${o.tag}`)
  )
  return o.sub === undefined
    ? line
    : h.span.class("ui-player-stack").children(line, h.span.class("ui-player-sub").children(o.sub as never))
}

/** W or L, in green or red. */
export const WinLoss = <M>(h: Html.H<M>, win: boolean) =>
  h.span.class(win ? "ui-wl win" : "ui-wl loss").attr("aria-label", win ? t("result.win") : t("result.loss")).children(
    win ? t("result.win.short") : t("result.loss.short")
  )

/** A series of W and L (the latest games). */
export const WinLossStrip = <M>(h: Html.H<M>, results: ReadonlyArray<boolean>) =>
  h.span.class("ui-wl-strip").children(results.map((w, i) => h.span.key(String(i)).children(WinLoss(h, w))))

/** Kills / deaths / assists, with the ratio discreet. */
/** `digits`: decimals of the kills, deaths and assists (1 for averages, so that every number has the same width). */
export const KDA = <M>(
  h: Html.H<M>,
  o: { readonly k: number; readonly d: number; readonly a: number; readonly digits?: number }
) => {
  const ratio = o.d === 0 ? o.k + o.a : (o.k + o.a) / o.d
  const f = (x: number) => (o.digits === undefined ? `${x}` : x.toFixed(o.digits))
  return h.span.class("ui-kda").children(
    h.span.class("mono").children(
      f(o.k),
      h.i.children("/"),
      h.span.class("d").children(f(o.d)),
      h.i.children("/"),
      f(o.a)
    ),
    h.span.class("ui-kda-ratio mono").children(num(ratio, 2))
  )
}
