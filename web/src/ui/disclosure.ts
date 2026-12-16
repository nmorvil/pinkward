// The open/closed state shared by the components that open a floating panel (Popover, Select, Tooltip, EditableChip).
import { UiSchema } from "@effect/ui"
import { Schema } from "effect"

/** The open flag of a panel that opens and closes on its own. */
export const DisclosureModel = Schema.Struct({ open: Schema.Boolean })

/** The open and close requests the kit's floating surfaces emit. */
export const DisclosureMsg = UiSchema.TaggedEnum({ RequestedOpen: {}, RequestedClose: {} })

export const closed = () => ({ open: false })

export const ignore = () => undefined

/** The update handlers of the open/close messages. */
export const disclosureUpdate = {
  RequestedOpen: () => ({ open: true }),
  RequestedClose: () => ({ open: false })
}
