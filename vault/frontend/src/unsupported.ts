import type { Field, Kind } from './api'

type SupportedField = Field & { kind: Kind }

export const UNSUPPORTED = 'Not supported by this version of the vault'

export const isSupported = (field: Field): field is SupportedField => field.kind !== 'unknown'

export const cannotBeSaved = ({ fields }: { fields: Field[] }) => !fields.every(isSupported)

export const whyNot = (action: 'edited' | 'kept') =>
  `It can’t be ${action}: this version of the vault would lose the fields it doesn’t support.`
