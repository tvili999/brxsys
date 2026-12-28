import { expect, it } from 'vitest'
import { runDot, tabForKey } from './tabs'

it('goes round the tabs with the arrows', () => {
  expect(tabForKey('comments', 'ArrowRight')).toBe('activity')
  expect(tabForKey('execution', 'ArrowRight')).toBe('comments')
  expect(tabForKey('activity', 'ArrowLeft')).toBe('comments')
  expect(tabForKey('comments', 'ArrowLeft')).toBe('execution')
})

it('goes to the ends with Home and End, and nowhere with other keys', () => {
  expect(tabForKey('activity', 'Home')).toBe('comments')
  expect(tabForKey('activity', 'End')).toBe('execution')
  expect(tabForKey('activity', 'Enter')).toBeNull()
})

it('has a dot for a latest run that is running or failed', () => {
  expect(runDot([{ status: 'running' }, { status: 'failed' }])?.tone).toBe('blue')
  expect(runDot([{ status: 'failed' }, { status: 'running' }])?.tone).toBe('rose')
})

it('has no dot without runs, or when the latest one succeeded or was stopped', () => {
  expect(runDot([])).toBeNull()
  expect(runDot([{ status: 'succeeded' }, { status: 'failed' }])).toBeNull()
  expect(runDot([{ status: 'stopped' }])).toBeNull()
})
