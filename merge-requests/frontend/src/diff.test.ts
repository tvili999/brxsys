import { describe, expect, it } from 'vitest'
import { columns, pairLines, parseDiff, type Line } from './diff'

const short = ({ kind, old, new: now, text }: Line) => [kind, old, now, text]

describe('parseDiff', () => {
  it('numbers the lines of every part', () => {
    const diff = '@@ -80,3 +80,4 @@ impl Runner {\n a\n-b\n+c\n+d\n e\n@@ -200 +201 @@\n-x\n+y\n'
    expect(parseDiff(diff).map(short)).toEqual([
      ['hunk', null, null, '@@ -80,3 +80,4 @@ impl Runner {'],
      ['context', 80, 80, 'a'],
      ['removed', 81, null, 'b'],
      ['added', null, 81, 'c'],
      ['added', null, 82, 'd'],
      ['context', 82, 83, 'e'],
      ['hunk', null, null, '@@ -200 +201 @@'],
      ['removed', 200, null, 'x'],
      ['added', null, 201, 'y'],
    ])
  })

  it('skips the headers, but not lines that look like them', () => {
    const diff = 'diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n--- a comment\n+++ i\n @@ -1 +1 @@\n'
    expect(parseDiff(diff).slice(1).map(short)).toEqual([
      ['removed', 1, null, '-- a comment'],
      ['added', null, 1, '++ i'],
      ['context', 2, 2, '@@ -1 +1 @@'],
    ])
  })

  it('reads new and deleted files', () => {
    expect(parseDiff('@@ -0,0 +1 @@\n+a\n')[1]).toMatchObject({ kind: 'added', old: null, new: 1 })
    expect(parseDiff('@@ -1 +0,0 @@\n-a\n')[1]).toMatchObject({ kind: 'removed', old: 1, new: null })
  })

  it('says where the line break at the end is missing', () => {
    const diff = '@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+a\n'
    expect(parseDiff(diff).map((line) => line.kind)).toEqual(['hunk', 'removed', 'note', 'added'])
    expect(parseDiff(diff)[2].text).toBe('No newline at end of file')
  })

  it('keeps empty lines, tabs and markup, and takes other line ends', () => {
    const diff = '@@ -1,3 +1,3 @@\n\n \t<b>&amp;\r\n+\n-last'
    expect(parseDiff(diff).slice(1).map(short)).toEqual([
      ['context', 1, 1, ''],
      ['context', 2, 2, '\t<b>&amp;'],
      ['added', null, 3, ''],
      ['removed', 3, null, 'last'],
    ])
  })

  it('has no lines when there are none, or none it can read', () => {
    for (const diff of ['', 'Binary files a and b differ\n', '@@@ -1 -1 +1 @@@\n++a\n']) expect(parseDiff(diff)).toEqual([])
  })
})

describe('pairLines', () => {
  const pairs = (diff: string) => pairLines(parseDiff(diff)).map(({ left, right }) => [left?.text ?? null, right?.text ?? null])

  it('puts what replaces a line beside it', () => {
    expect(pairs('@@ -1,4 +1,3 @@\n a\n-b\n-c\n+d\n e\n+f\n').slice(1)).toEqual([
      ['a', 'a'],
      ['b', 'd'],
      ['c', null],
      ['e', 'e'],
      [null, 'f'],
    ])
  })

  it('keeps a note on the side of its line', () => {
    const note = '\\ No newline\n'
    expect(pairs(`@@ -1 +1 @@\n-a\n${note}+b\n`).slice(1)).toEqual([
      ['a', 'b'],
      ['No newline', null],
    ])
    expect(pairs(`@@ -1 +1,2 @@\n+b\n a\n${note}`).slice(1)).toEqual([
      [null, 'b'],
      ['a', 'a'],
      ['No newline', 'No newline'],
    ])
  })
})

it('measures tabs and wide letters', () => {
  expect(columns('abc')).toBe(3)
  expect(columns('\ta\tb')).toBe(9)
  expect(columns('é漢👍')).toBe(5)
})
