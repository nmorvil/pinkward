// What a request of the API can fail with. The screens show `errorText` in their error state (with a retry).
import { Schema } from "effect"
import { t } from "../i18n/index.ts"

/** The server answered with an error status (a 404 for an unknown player, a 400 for a bad filter). */
export class HttpError
  extends Schema.TaggedError<HttpError>()("HttpError", { url: Schema.String, status: Schema.Number })
{}

/** The answer does not have the shape the screens expect: a server newer or older than this front end. */
export class DecodeError extends Schema.TaggedError<DecodeError>()("DecodeError", {
  url: Schema.String,
  issue: Schema.String
}) {}

/** No answer: the server is down or the network is cut. */
export class NetworkError extends Schema.TaggedError<NetworkError>()("NetworkError", {
  url: Schema.String,
  reason: Schema.String
}) {}

/** The request was cut because nobody waited for it any more, or a request of the user came first. */
export class Aborted extends Schema.TaggedError<Aborted>()("Aborted", { url: Schema.String }) {}

export const ApiError = Schema.Union([HttpError, DecodeError, NetworkError, Aborted])
export type ApiError = typeof ApiError.Type

/** The line the error state shows; the technical detail is logged when the request fails (`api.ts`). */
export const errorText = (e: ApiError): string => {
  switch (e._tag) {
    case "HttpError":
      return t("errors.http", { status: e.status })
    case "DecodeError":
      return t("errors.decode")
    case "NetworkError":
      return t("errors.network")
    case "Aborted":
      return t("errors.aborted")
  }
}
