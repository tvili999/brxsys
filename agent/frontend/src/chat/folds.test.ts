import { describe, expect, it, vi } from 'vitest'
import type { ContentBlock, Fold, Message } from '../api'

vi.mock('../session', () => ({ session: {} }))
const { buildPieces } = await import('./chains')
const { foldedMessages, foldLabel } = await import('./folds')

const text = (text: string): ContentBlock => ({ type: 'text', text })
const call = (id: string): ContentBlock => ({ type: 'tool_use', id, name: 'look', input: {} })
const result = (id: string): ContentBlock => ({ type: 'tool_result', tool_use_id: id, content: [], is_error: false })
const thinking: ContentBlock = { type: 'thinking', thinking: 'hm' }

const message = (id: number, role: Message['role'], ...content: ContentBlock[]): Message => ({
  id,
  role,
  content,
  created_at: '',
})

const fold = (number: number, first_message: number, last_message: number): Fold => ({
  number,
  first_message,
  last_message,
  note: 'n',
  tokens_before: 37_540,
  tokens_after: 1_600,
  can_unfold: true,
})

const messages = [
  message(1, 'user', text('before')),
  message(2, 'assistant', call('a')),
  message(3, 'user', result('a')),
  message(4, 'assistant', text('answer 0')),
  message(5, 'user', text('look')),
  message(6, 'assistant', thinking, text('let me see'), call('b'), call('c')),
  message(7, 'user', result('b'), result('c')),
  message(8, 'assistant', thinking, text('answer 1')),
  message(9, 'user', text('and that')),
  message(10, 'assistant', text('stopped at'), call('d')),
  message(11, 'user', result('d')),
  message(12, 'user', text('next')),
  message(13, 'assistant', call('e')),
]

/** What shows of the messages, and under which fold it is. */
function shown(from: number, folds: Fold[]) {
  const loaded = messages.slice(from)
  const folded = foldedMessages(loaded, folds)
  const sources = loaded
    .filter((message) => message.content[0].type !== 'tool_result')
    .map((message) => ({
      key: `m${message.id}`,
      role: message.role,
      blocks: message.content,
      running: false,
      folded: folded.get(message.id),
    }))
  return buildPieces(sources, () => false).map((piece) => [
    piece.kind === 'chain' ? 'chain' : piece.kind === 'block' && piece.block.type === 'text' ? piece.block.text : piece.key,
    piece.fold?.number,
  ])
}

describe('folded work', () => {
  it('leaves the user’s messages and the final answers in view', () => {
    expect(shown(0, [fold(2, 5, 11)])).toEqual([
      ['before', undefined],
      ['call:a', undefined],
      ['answer 0', undefined],
      ['look', undefined],
      ['m6:0', 2],
      ['let me see', 2],
      ['chain', 2],
      ['m8:0', 2],
      ['answer 1', undefined],
      ['and that', undefined],
      ['stopped at', undefined],
      ['call:d', 2],
      ['next', undefined],
      ['call:e', undefined],
    ])
  })

  it('works on what is loaded, with several folds', () => {
    const folds = shown(6, [fold(1, 1, 4), fold(2, 5, 8), fold(3, 9, 11)])
    expect(folds.slice(0, 5)).toEqual([
      ['m8:0', 2],
      ['answer 1', undefined],
      ['and that', undefined],
      ['stopped at', undefined],
      ['call:d', 3],
    ])
    expect(shown(0, []).every(([, number]) => number === undefined)).toBe(true)
  })

  it('says how much it took and takes', () => {
    expect(foldLabel(fold(1, 1, 2))).toBe('Folded: 37.5k → 1.6k tokens')
    expect(foldLabel({ ...fold(1, 1, 2), tokens_before: 120_400, tokens_after: 950 })).toBe('Folded: 120k → 950 tokens')
  })
})
