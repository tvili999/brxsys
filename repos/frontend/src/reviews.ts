import { count, fields, Nonsense, readAbout, type Review } from './contract'

export const LISTED_STATES = ['open', 'merged', 'closed'] as const

export type ListedState = (typeof LISTED_STATES)[number]

export type Filter = { state: ListedState; search: string }

export const EVERY_OPEN_ONE: Filter = { state: 'open', search: '' }

export type ListedReview = Omit<Review, 'version'> & { updatedAt: string | null; comments: number | null; isFromFork: boolean }

export type ReviewPage = { reviews: ListedReview[]; next: string | null }

export const isSameFilter = (a: Filter, b: Filter) => a.state === b.state && a.search === b.search

export function eachOnce(reviews: ListedReview[]): ListedReview[] {
  const seen = new Set<string>()
  return reviews.filter(({ url }) => !seen.has(url) && seen.add(url))
}

function readListed(data: unknown): ListedReview {
  const from = fields(data)
  const updatedAt = typeof from.updated_at === 'string' && !Number.isNaN(Date.parse(from.updated_at)) ? from.updated_at : null
  return { ...readAbout(from), updatedAt, comments: count(from.comments), isFromFork: from.from_fork === true }
}

export function readReviewPage(data: unknown): ReviewPage {
  const from = fields(data)
  if (!Array.isArray(from.reviews)) throw new Nonsense()
  return { reviews: eachOnce(from.reviews.map(readListed)), next: typeof from.next === 'string' && from.next ? from.next : null }
}

export function pathOfPage(project: string, { state, search }: Filter, page: string | null): string {
  const query = new URLSearchParams({ url: project, state })
  if (search) query.set('search', search)
  if (page !== null) query.set('page', page)
  return `reviews?${query}`
}
