import type { charts as En } from "../en/charts.ts"

export const charts: Record<keyof typeof En, string> = {
  "chart.percentile": "{n} percentile",
  "chart.trend": "Tendance : {label}",
  "chart.distribution": "{label} : {value}, au-dessus de {pct} % des {n} joueurs de référence",
  "chart.distribution.note": "Où il se situe parmi les {n} joueurs de référence : mieux que {pct} %.",
  "chart.profile": "Profil de {player} : {metrics}",
  "chart.profile.vs": "Profil de {player} comparé à {other} : {metrics}",
  "chart.metric": "{label} {pct}",
  "chart.metric.value": "{label} {pct}, {value}",
  "chart.titled": "{title} : {text}",
  "chart.radar.axis": "{label} {a}",
  "chart.radar.axis.vs": "{label} {a} contre {b}",
  "chart.player.value": "{player} : {value}",
  "chart.swarm": "{title} : {n} joueurs de référence, médiane {median}. Mis en avant : {names}",
  "chart.median": "Médiane {value}",
  "chart.histogram": "{title} : {n} joueurs",
  "chart.histogram.me": "{title} : {n} joueurs, {me}",
  "chart.range": "{from} à {to}",
  "chart.players": "{n} joueurs",
  "chart.lp": "Courbe de LP : {net} LP du {from} au {to}, sommet {peak}",
  "chart.lp.point": "{rank} {lp} LP",
  "chart.lp.record": "{wins} V / {losses} D",
  "ordinal.one": "{n}er",
  "ordinal.two": "{n}e",
  "ordinal.few": "{n}e",
  "ordinal.other": "{n}e"
}
