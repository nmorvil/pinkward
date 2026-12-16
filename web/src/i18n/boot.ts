// Chooses the language before any component module is evaluated: `?lang=<tag>` in the address, else the instance's
// default (`DEFAULT_LANGUAGE` in `project.ts`), not the browser's: a scouting team shares one language.
import { DEFAULT_LANGUAGE } from "../project.ts"
import { useLanguage } from "./index.ts"

useLanguage(new URLSearchParams(location.search).get("lang") ?? DEFAULT_LANGUAGE)
