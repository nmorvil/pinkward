// French: same keys as English, checked by the compiler (`Messages`).
import type { Messages } from "../../index.ts"
import { charts } from "./charts.ts"
import type { kit } from "./kit.ts"
import type { maps } from "./maps.ts"
import { screens } from "./screens.ts"
import { ui } from "./ui.ts"

const base = { ...ui, ...charts, ...screens } as const
type Extra =
  & { readonly [K in keyof typeof kit]: (typeof kit)[K] }
  & { readonly [K in keyof typeof maps]: (typeof maps)[K] }

const messages = base as typeof base & Extra as unknown as Messages

export default { locale: "fr-FR", messages }
