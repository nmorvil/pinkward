// French: same keys as English, checked by the compiler (`Messages`).
import type { Messages } from "../index.ts"
import { charts } from "./charts.fr.ts"
import type { kit } from "./kit.fr.ts"
import type { maps } from "./maps.fr.ts"
import { screens } from "./screens.fr.ts"
import { ui } from "./ui.fr.ts"

const base = { ...ui, ...charts, ...screens } as const
type Extra =
  & { readonly [K in keyof typeof kit]: (typeof kit)[K] }
  & { readonly [K in keyof typeof maps]: (typeof maps)[K] }

const messages = base as typeof base & Extra as unknown as Messages

export default { locale: "fr-FR", messages }
