import { expect, it } from 'vitest'
import type { Tab } from '../route'
import { runDot, tabForKey } from './tabs'

const TABS: Tab[] = ['comments', 'activity', 'execution', 'view/demo_app/demo']

it('goes round the tabs with the arrows', () => {
  expect(tabForKey(TABS, 'comments', 'ArrowRight')).toBe('activity')
  expect(tabForKey(TABS, 'execution', 'ArrowRight')).toBe('view/demo_app/demo')
  expect(tabForKey(TABS, 'view/demo_app/demo', 'ArrowRight')).toBe('comments')
  expect(tabForKey(TABS, 'activity', 'ArrowLeft')).toBe('comments')
  expect(tabForKey(TABS, 'comments', 'ArrowLeft')).toBe('view/demo_app/demo')
})

it('goes to the ends with Home and End, and nowhere with other keys', () => {
  expect(tabForKey(TABS, 'activity', 'Home')).toBe('comments')
  expect(tabForKey(TABS, 'activity', 'End')).toBe('view/demo_app/demo')
  expect(tabForKey(TABS, 'activity', 'Enter')).toBeNull()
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
