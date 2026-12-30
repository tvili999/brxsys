import type { Field, FieldInput, FormKind } from '../api'
import { setupKeyProblem, type SetupKeyProblem } from '../totp/setupKey'

type SavedField = Pick<Field, 'id' | 'value'> & {
  kind: FormKind
  file?: { name: string; size: number }
}

export type Row = {
  key: number
  saved?: SavedField
  name: string
  kind: FormKind
  value: string
  file: File | null
  shown: boolean
  wasLeft: boolean
}

export type KindOption = { kind: FormKind; label: string }

export const KINDS: KindOption[] = [
  { kind: 'secret', label: 'Secret' },
  { kind: 'text', label: 'Text' },
  { kind: 'file', label: 'File' },
]

export const ONE_TIME_CODE: KindOption = { kind: 'totp', label: 'One-time code' }

export const NEEDS_NEW_VALUE = 'Changing the kind needs a new value'

const SETUP_KEY_PROBLEMS: Record<SetupKeyProblem, string> = {
  'not-a-key': 'This isn’t a valid setup key: it has only the letters A to Z and the digits 2 to 7',
  'counter-based': 'Counter-based codes aren’t supported, only time-based ones',
  'google-export': 'Exports of Google Authenticator aren’t supported: use the setup key the service gave',
  steam: 'Steam’s codes aren’t supported',
  'unsupported-code': 'This link asks for codes of a length, period or algorithm that isn’t supported',
}

let nextKey = 0

export const newRow = (row: Partial<Row> = {}): Row => ({
  key: nextKey++,
  name: '',
  kind: 'secret',
  value: '',
  file: null,
  shown: false,
  wasLeft: false,
  ...row,
})

export const savedRow = (name: string, saved: SavedField): Row =>
  newRow({ name, saved, kind: saved.kind, value: saved.value ?? '' })

export function withKind(row: Row, kind: FormKind): Row {
  const next = { ...row, kind, wasLeft: false }
  const savedText = row.saved?.value ?? ''
  if (kind === 'totp' && row.value === savedText) return { ...next, value: '' }
  if (kind === row.saved?.kind && row.value === '') return { ...next, value: savedText }
  return next
}

export const needsNewValue = ({ saved, kind }: Row) =>
  saved !== undefined && saved.kind !== kind && [saved.kind, kind].includes('totp')

export const keepsValue = (row: Row) => row.saved !== undefined && !needsNewValue(row)

export function rowProblem(row: Row): string | null {
  const isEmpty = row.kind === 'file' ? row.file === null : row.value.trim() === ''
  if (isEmpty && needsNewValue(row)) return NEEDS_NEW_VALUE
  if (row.kind !== 'totp') return null
  if (isEmpty) return keepsValue(row) ? null : 'Enter a setup key or an otpauth:// link'
  const problem = setupKeyProblem(row.value)
  return problem && SETUP_KEY_PROBLEMS[problem]
}

export async function fieldInput(row: Row, readFile: (file: File) => Promise<string>): Promise<FieldInput> {
  const input: FieldInput = { id: row.saved?.id, name: row.name.trim(), kind: row.kind }
  if (row.kind === 'file') {
    if (row.file) input.file = { name: row.file.name, type: row.file.type, content: await readFile(row.file) }
  } else if (row.value !== '' || !row.saved) {
    input.value = row.value
  }
  return input
}
