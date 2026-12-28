import { expect, it } from 'vitest'
import { isAddress, nameProblem, shortAddress, valueProblem } from './metadata'

it('says what is wrong with a name', () => {
  for (const name of ['mr', 'a.b_c-9', '...', 'constructor', 'n'.repeat(64)]) expect(nameProblem(name, ['branch'])).toBeNull()
  expect(nameProblem('', [])).toBe('Give it a name.')
  for (const name of ['MR', 'a b', 'é', 'a/b', 'n'.repeat(65)]) expect(nameProblem(name, [])).toMatch(/at most 64/)
  for (const name of ['.', '..']) expect(nameProblem(name, [])).toMatch(/just/)
  expect(nameProblem('mr', ['mr'])).toBe('There’s already a value named “mr”.')
})

it('says what is wrong with a value', () => {
  for (const value of ['x', '🙂'.repeat(2000)]) expect(valueProblem(value)).toBeNull()
  for (const value of ['', ' \n']) expect(valueProblem(value)).toBe('Give it a value.')
  expect(valueProblem('x'.repeat(2001))).toBe('A value is at most 2,000 characters; this has 2,001.')
})

it('links http(s) addresses only', () => {
  for (const value of ['https://example.com', 'HTTP://example.com/a?b#c', 'http://192.0.2.1:8080/']) expect(isAddress(value)).toBe(true)
  const others = [
    'javascript:alert(1)',
    'javascript://example.com/%0aalert(1)',
    ' https://example.com',
    'https://example.com and more',
    'https://a\nb',
    'https://',
    'https:///a',
    'https://a:b:c',
    'data:text/html,x',
    '//example.com',
    'example.com',
    '<a href="https://example.com">x</a>',
  ]
  for (const value of others) expect(isAddress(value), value).toBe(false)
})

it('shortens an address to its end', () => {
  expect(shortAddress('https://git.example.com/group/project/-/merge_requests/41')).toBe('…/merge_requests/41')
  expect(shortAddress('https://git.example.com/group/project/pull/41/?tab=a/b#c')).toBe('…/pull/41?tab=a/b#c')
  expect(shortAddress('https://example.com/a/b/')).toBe('example.com/a/b')
  expect(shortAddress('https://a-long-name.example.com/docs')).toBe('a-long-name.example.com/docs')
})
