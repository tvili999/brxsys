import { describe, expect, it } from 'vitest'
import type { ChangedFile } from './contract'
import { countLines, LONG_FILE, prepareFiles, readingLine, whyNoLines } from './files'

const file = (path: string, rest: Partial<ChangedFile> = {}): ChangedFile => ({
  old_path: path,
  new_path: path,
  change: 'changed',
  added: 1,
  removed: 0,
  diff: '@@ -1 +1,2 @@\n a\n+b\n',
  no_diff: null,
  generated: false,
  ...rest,
})
const one = (rest: Partial<ChangedFile>) => prepareFiles([file('a', rest)]).items[0]

describe('prepareFiles', () => {
  it('orders the files as the tree does', () => {
    const { items, tree } = prepareFiles([file('b'), file('src/z'), file('src/lib/x')])
    expect(items.map((item) => item.path)).toEqual(['src/lib/x', 'src/z', 'b'])
    expect(tree.at(-1)).toEqual({ kind: 'file', name: 'b', file: 2 })
  })

  it('goes by the old path of a deleted file, and the new one of a renamed file', () => {
    expect(one({ change: 'deleted', old_path: 'old', new_path: '/dev/null' }).path).toBe('old')
    expect(one({ change: 'renamed', old_path: 'old', new_path: 'new' }).path).toBe('new')
  })

  it('names files apart that have the same path', () => {
    const { items } = prepareFiles([file('a', { change: 'deleted' }), file('a', { change: 'added' })])
    expect(new Set(items.map((item) => item.id)).size).toBe(2)
  })

  it('starts with deleted, generated and very long files folded', () => {
    const long = (lines: number) => `@@ -0,0 +1,${lines} @@\n${'+a\n'.repeat(lines)}`
    expect(one({}).startsFolded).toBe(false)
    expect(one({ change: 'deleted' }).startsFolded).toBe(true)
    expect(one({ generated: true }).startsFolded).toBe(true)
    expect(one({ diff: long(LONG_FILE - 1) }).startsFolded).toBe(false)
    expect(one({ diff: long(LONG_FILE) }).startsFolded).toBe(true)
  })

  it('measures each side', () => {
    expect(one({ diff: '@@ -1 +1 @@ a long name of a function\n-abc\n+\tab\n' }).width).toEqual({ all: 6, left: 3, right: 6 })
  })
})

it('counts the lines that are known', () => {
  const files = [file('a', { added: 3, removed: 1 }), file('b', { added: null, removed: null }), file('c', { removed: 2 })]
  expect(countLines(files)).toEqual({ added: 4, removed: 3 })
})

it('says why a file has no lines', () => {
  const why = (rest: Partial<ChangedFile>) => whyNoLines(one(rest))
  expect(why({})).toBe(null)
  for (const reason of ['binary', 'too_large'] as const) expect(why({ diff: null, no_diff: reason })?.elsewhere).toBe(true)
  expect(why({ diff: null })?.elsewhere).toBe(true)
  expect(why({ diff: 'Binary files a and b differ\n' })?.elsewhere).toBe(true)
  for (const change of ['added', 'renamed', 'changed'] as const) expect(why({ diff: '', change })?.elsewhere).toBe(false)
})

it('reads down to the last file', () => {
  expect(readingLine(0, 5000, 800)).toBe(40)
  expect(readingLine(4000, 5000, 800)).toBe(40)
  expect(readingLine(4600, 5000, 800)).toBe(420)
  expect(readingLine(5000, 5000, 800)).toBe(800)
  // A page a bit higher than the window starts at its first file too.
  expect(readingLine(0, 100, 800)).toBe(40)
  expect(readingLine(100, 100, 800)).toBe(800)
  expect(readingLine(0, 0, 800)).toBe(40)
})
