import { expect, it } from 'vitest'
import { formatDay, formatDuration, formatMoment, sameDay, untilTomorrow } from './times'

it('names the day of a moment', () => {
  const now = new Date(2026, 11, 16, 9, 30)
  const day = (date: Date) => formatMoment(date.toISOString(), now).split(' ')[0]
  expect(day(new Date(2026, 11, 16, 0, 0))).toBe('Today')
  expect(day(new Date(2026, 11, 15, 23, 59))).toBe('Yesterday')
  const monday = new Date(2026, 11, 14, 10, 50)
  expect(day(monday)).toBe(monday.toLocaleDateString(undefined, { weekday: 'long' }))
  // A week ago has today's weekday: the date tells them apart.
  const week = new Date(2026, 11, 9, 23, 0)
  expect(formatMoment(week.toISOString(), now)).toContain(week.toLocaleDateString(undefined, { day: 'numeric', month: 'short' }))
  expect(formatMoment(new Date(2025, 11, 16).toISOString(), now)).toContain('2025')
  expect(day(new Date(2026, 11, 18))).toBe('Today')
  expect(formatMoment('garbage', now)).toBe('Unknown date --:--')
})

it('says how long something took', () => {
  const after = (seconds: number) => formatDuration('2026-12-01T10:00:00Z', new Date(Date.UTC(2026, 11, 1, 10, 0, seconds)).toISOString())
  expect(after(-5)).toBe('0 s')
  expect(after(40)).toBe('40 s')
  expect(after(18 * 60 + 59)).toBe('18 min')
  expect(after(65 * 60)).toBe('1 h 5 min')
  expect(after(120 * 60)).toBe('2 h')
})

it('tells days apart at midnight', () => {
  const at = (...date: [number, number, number, number, number, number]) => new Date(...date).toISOString()
  const last = at(2026, 11, 15, 23, 59, 59)
  const first = at(2026, 11, 16, 0, 0, 0)
  expect(sameDay(last, first)).toBe(false)
  expect(sameDay(first, at(2026, 11, 16, 23, 59, 59))).toBe(true)
  expect(sameDay(first, at(2025, 11, 16, 0, 0, 0))).toBe(false)
  expect(formatDay(last, new Date(2026, 11, 15, 23, 59, 59))).toBe('Today')
  expect(formatDay(last, new Date(2026, 11, 16, 0, 0, 0))).toBe('Yesterday')
  expect(untilTomorrow(new Date(2026, 11, 31, 23, 59, 58))).toBe(2000)
})
