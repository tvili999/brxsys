import { expect, it } from 'vitest'
import { misfit, type Schema } from './misfit.js'

const schema: Schema = {
  type: 'object',
  properties: {
    task_ids: { type: 'array', items: { type: 'integer', minimum: 1 }, minItems: 1, maxItems: 3, uniqueItems: true },
    when: { type: 'string', enum: ['now', 'later'], title: 'When' },
    note: { type: ['string', 'null'], minLength: 1, maxLength: 3 },
    points: { type: 'object', additionalProperties: { type: 'number', maximum: 5 } },
  },
  required: ['task_ids'],
  additionalProperties: false,
}

it('takes what fits', () => {
  for (const more of [{}, { when: 'now', note: null }, { note: '👍👍👍', points: { a: 1.5, constructor: 5 } }]) {
    expect(misfit(schema, { task_ids: [2, 1], ...more })).toBeNull()
  }
  expect(misfit({ type: 'object', properties: {} }, { more: 1 })).toBeNull()
})

it('says what doesn’t fit, for the user', () => {
  for (const [value, said] of [
    [null, 'The answer is missing'],
    [[], 'The answer must be an object'],
    [{}, '“task ids” is missing'],
    [{ task_ids: [] }, '“task ids” needs at least 1 item'],
    [{ task_ids: [1, 2, 3, 4] }, '“task ids” can have at most 3 items'],
    [{ task_ids: [1, 1] }, '“task ids” has something twice'],
    [{ task_ids: [1, 2.5] }, '“task ids”, item 2, must be a whole number'],
    [{ task_ids: [0] }, '“task ids”, item 1, must be at least 1'],
    [{ task_ids: [1], when: 'never' }, '“When” must be one of: now, later'],
    [{ task_ids: [1], note: '' }, '“note” is empty'],
    [{ task_ids: [1], note: 'long' }, '“note” can have at most 3 characters, and has 4'],
    [{ task_ids: [1], note: 1 }, '“note” must be a text or empty'],
    [{ task_ids: [1], points: { a: 6 } }, '“a” must be at most 5'],
    [{ task_ids: [1], other: 1 }, '“other” isn’t part of the answer'],
    [JSON.parse('{"task_ids":[1],"__proto__":1}'), '“  proto  ” isn’t part of the answer'],
  ] as const) {
    expect(misfit(schema, value)).toBe(said)
  }
})

it('compares objects whatever the order of their keys', () => {
  const list: Schema = { type: 'array', uniqueItems: true }
  expect(misfit(list, [{ a: 1, b: [2] }, { b: [2], a: 1 }])).toMatch('twice')
  expect(misfit({ type: 'object', enum: [{ a: 1, b: 2 }] }, { b: 2, a: 1 })).toBeNull()
})
