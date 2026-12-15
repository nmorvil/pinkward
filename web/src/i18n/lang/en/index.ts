// English: the reference dictionary. Other languages are typed against it (see `../fr/index.ts`).
// The dictionary is split by area; each language folder has the same shards with the same keys.
import { charts } from "./charts.ts"
import type { kit } from "./kit.ts"
import type { maps } from "./maps.ts"
import { screens } from "./screens.ts"
import { ui } from "./ui.ts"

const base = { ...ui, ...charts, ...screens } as const
type Extra =
  & { readonly [K in keyof typeof kit]: (typeof kit)[K] }
  & { readonly [K in keyof typeof maps]: (typeof maps)[K] }

const messages = base as typeof base & Extra

export default { locale: "en-US", messages }
