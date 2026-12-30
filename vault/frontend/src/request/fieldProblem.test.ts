import { expect, it } from 'vitest'
import { fieldProblem } from './fieldProblem'
import type { AskedField } from './params'

const KEY = 'JBSWY3DPEHPK3PXP'
const typed = (value: string) => ({ value, file: null })
const field = (type: AskedField['type'], required?: boolean): AskedField => ({ name: 'a', type, required })

it('asks for what is required, and only for that', () => {
  expect(fieldProblem(field('secret'), typed(' '))).toBe('Fill this in')
  expect(fieldProblem(field('file'), typed(''))).toBe('Choose a file')
  expect(fieldProblem(field('totp'), typed(''))).toBe('Enter a setup key or an otpauth:// link')
  for (const type of ['secret', 'file', 'totp'] as const) expect(fieldProblem(field(type, false), typed(' '))).toBeNull()
})

it('checks a setup key, also an optional one', () => {
  for (const required of [true, false]) {
    expect(fieldProblem(field('totp', required), typed(KEY))).toBeNull()
    expect(fieldProblem(field('totp', required), typed(`steam://${KEY}`))).toBe('Steam’s codes aren’t supported')
  }
  expect(fieldProblem(field('secret'), typed('not a key!'))).toBeNull()
})
