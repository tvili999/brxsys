import { expect, it } from 'vitest'
import type { Field } from './api'
import { cannotBeSaved } from './unsupported'

const field = (kind: Field['kind']): Field => ({ id: kind, name: kind, kind })

it('lets an entry be saved only when every field is of a kind it knows', () => {
  expect(cannotBeSaved({ fields: [field('text'), field('secret'), field('file'), field('totp')] })).toBe(false)
  expect(cannotBeSaved({ fields: [field('text'), field('unknown'), field('secret')] })).toBe(true)
})
