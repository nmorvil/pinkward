// Effect UI never decodes props or models: it compares props by reference or `Equal.equals` and uses the schemas for
// their types only. This schema gives an app-side value (a class instance, a Map, a plain interface) its real type
// without runtime validation, so component schemas need neither `Schema.Any` nor casts.
import { Schema } from "effect"

export const typed = <A>() => Schema.declare((_u: unknown): _u is A => true)
