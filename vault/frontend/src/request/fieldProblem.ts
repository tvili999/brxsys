import { setupKeyError } from '../totp/setupKey'
import type { AskedField } from './params'

export type Entered = { value: string; file: File | null }

export const isEmpty = ({ value, file }: Entered) => !file && !value.trim()

export function fieldProblem(field: AskedField, entered: Entered): string | null {
  if (isEmpty(entered) && field.required === false) return null
  if (field.type === 'totp') return setupKeyError(entered.value)
  if (!isEmpty(entered)) return null
  return field.type === 'file' ? 'Choose a file' : 'Fill this in'
}
