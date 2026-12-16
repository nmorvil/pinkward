# Translations of what the server sends

Pinkward ships in English. To translate the names of the metrics, ratings and categories, add one file per language
here, named after its tag (`fr.toml`, `pt-br.toml`). Every entry is optional: a missing one falls back to the English
text of the metric's header (`metrics/*.sql`), the rating's file (`ratings/*.toml`) or `metrics/categories.toml`.

```toml
[categories]
lane = "Phase de lane"

[metrics.gold_diff_15]
label = "Écart d'or à 15"
short = "GD@15"
description = "Or du joueur moins celui de son adversaire de lane à 15:00"

[ratings.overall]
label = "Note Pinkward"
description = "Moyenne pondérée des percentiles clés du rôle"
```

`pinkward check` refuses an entry that names no metric, rating or category, and an unknown field. The interface's own
texts (buttons, headings) are translated in `web/src/i18n/lang/<tag>/` (see `docs/ui.md`); `?lang=<tag>` in the
address, or `DEFAULT_LANGUAGE` in `web/src/project.ts`, picks the language.
