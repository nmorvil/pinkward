// Chooses the language before any component module is evaluated: `?lang=fr-FR`, else the browser's, else English.
import { useLanguage } from "./index.ts"

useLanguage(new URLSearchParams(location.search).get("lang") ?? navigator.language)
