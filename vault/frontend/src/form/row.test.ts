import { expect, it } from 'vitest'
import { fieldInput, needsNewValue, NEEDS_NEW_VALUE, newRow, rowProblem, savedRow, withKind } from './row'

const KEY = 'JBSWY3DPEHPK3PXP'
const text = savedRow('user', { id: 'a', kind: 'text', value: 'bot' })
const secret = savedRow('password', { id: 'b', kind: 'secret' })
const code = savedRow('otp', { id: 'c', kind: 'totp' })
const readFile = () => Promise.resolve('YSBrZXk=')

it('needs a new value only when the kind changes to or from a one-time code', () => {
  for (const row of [withKind(text, 'totp'), withKind(secret, 'totp'), withKind(code, 'secret'), withKind(code, 'file')]) {
    expect(needsNewValue(row)).toBe(true)
    expect(rowProblem(row)).toBe(NEEDS_NEW_VALUE)
  }
  for (const row of [text, code, withKind(text, 'secret'), withKind(secret, 'text'), withKind(withKind(code, 'text'), 'totp')]) {
    expect(needsNewValue(row)).toBe(false)
    expect(rowProblem(row)).toBeNull()
  }
})

it('is satisfied by a new value of the new kind', () => {
  expect(rowProblem({ ...withKind(secret, 'totp'), value: KEY })).toBeNull()
  expect(rowProblem({ ...withKind(code, 'secret'), value: 'hunter2' })).toBeNull()
  expect(rowProblem({ ...withKind(code, 'file'), file: new File(['a key'], 'id') })).toBeNull()
})

it('never takes the stored text for a setup key, and has it back when the kind is back', () => {
  const asCode = withKind(text, 'totp')
  expect(asCode.value).toBe('')
  expect(withKind(asCode, 'text').value).toBe('bot')
})

it('keeps what was typed when the kind changes', () => {
  const typed = { ...newRow(), value: KEY }
  expect(withKind(typed, 'totp').value).toBe(KEY)
  expect(withKind({ ...text, value: KEY }, 'totp').value).toBe(KEY)
})

it('checks a setup key, and asks for one in a new field', () => {
  const row = newRow({ kind: 'totp' })
  expect(rowProblem(row)).toBe('Enter a setup key or an otpauth:// link')
  expect(rowProblem({ ...row, value: `steam://${KEY}` })).toBe('Steam’s codes aren’t supported')
  expect(rowProblem({ ...row, value: KEY })).toBeNull()
  expect(rowProblem({ ...newRow(), value: 'not a key!' })).toBeNull()
})

it('sends a value only when there is a new one', async () => {
  expect(await fieldInput({ ...secret, name: ' token ' }, readFile)).toEqual({ id: 'b', name: 'token', kind: 'secret' })
  expect(await fieldInput({ ...secret, value: 'x' }, readFile)).toEqual({ id: 'b', name: 'password', kind: 'secret', value: 'x' })
  expect(await fieldInput(newRow({ name: 'pin' }), readFile)).toEqual({ id: undefined, name: 'pin', kind: 'secret', value: '' })
  expect(await fieldInput({ ...code, value: ' ' }, readFile)).toEqual({ id: 'c', name: 'otp', kind: 'totp' })
  expect(await fieldInput({ ...code, value: KEY }, readFile)).toEqual({ id: 'c', name: 'otp', kind: 'totp', value: KEY })
  const file = new File(['a key'], 'id', { type: 'text/plain' })
  expect(await fieldInput(newRow({ name: 'key', kind: 'file', file }), readFile)).toEqual({
    id: undefined,
    name: 'key',
    kind: 'file',
    file: { name: 'id', type: 'text/plain', content: 'YSBrZXk=' },
  })
})
