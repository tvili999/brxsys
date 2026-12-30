import type { Field, FieldInput, Kind } from '../api'
import { setupKeyError } from '../totp/setupKey'

type SavedField = Pick<Field, 'id' | 'value'> & {
  kind: Kind
  file?: { name: string; size: number }
}

export type RowImage =
  | { status: 'none' }
  | { status: 'reading'; reading: number }
  | { status: 'read'; link: string }
  | { status: 'failed'; problem: string }

export const NO_IMAGE: RowImage = { status: 'none' }
export const IMAGE_BEING_READ = 'Reading the image…'

export type Row = {
  key: number
  saved?: SavedField
  name: string
  kind: Kind
  value: string
  file: File | null
  shown: boolean
  wasLeft: boolean
  image: RowImage
}

export const KINDS: { kind: Kind; label: string }[] = [
  { kind: 'secret', label: 'Secret' },
  { kind: 'text', label: 'Text' },
  { kind: 'file', label: 'File' },
  { kind: 'totp', label: 'One-time code' },
]

export const NEEDS_NEW_VALUE = 'Changing the kind needs a new value'

let nextKey = 0

export const newRow = (row: Partial<Row> = {}): Row => ({
  key: nextKey++,
  name: '',
  kind: 'secret',
  value: '',
  file: null,
  shown: false,
  wasLeft: false,
  image: NO_IMAGE,
  ...row,
})

export const savedRow = (name: string, saved: SavedField): Row =>
  newRow({ name, saved, kind: saved.kind, value: saved.value ?? '' })

export function withKind(row: Row, kind: Kind): Row {
  const next = { ...row, kind, wasLeft: false, image: NO_IMAGE }
  const savedText = row.saved?.value ?? ''
  if (kind === 'totp' && row.value === savedText) return { ...next, value: '' }
  if (kind === row.saved?.kind && row.value === '') return { ...next, value: savedText }
  return next
}

export const needsNewValue = ({ saved, kind }: Row) =>
  saved !== undefined && saved.kind !== kind && [saved.kind, kind].includes('totp')

export const keepsValue = (row: Row) => row.saved !== undefined && !needsNewValue(row)

const isBlank = (row: Row) => row.value.trim() === ''

export function rowProblem(row: Row): string | null {
  if (row.image.status === 'reading') return IMAGE_BEING_READ
  const isEmpty = row.kind === 'file' ? row.file === null : isBlank(row)
  if (isEmpty && needsNewValue(row)) return NEEDS_NEW_VALUE
  if (row.kind !== 'totp') return null
  return isEmpty && keepsValue(row) ? null : setupKeyError(row.value)
}

export async function fieldInput(row: Row, readFile: (file: File) => Promise<string>): Promise<FieldInput> {
  const input: FieldInput = { id: row.saved?.id, name: row.name.trim(), kind: row.kind }
  if (row.kind === 'file') {
    if (row.file) input.file = { name: row.file.name, type: row.file.type, content: await readFile(row.file) }
  } else if (!row.saved || (row.kind === 'totp' ? !isBlank(row) : row.value !== '')) {
    input.value = row.value
  }
  return input
}
