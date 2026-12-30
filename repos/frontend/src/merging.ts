import { count, fields, Nonsense, oneOf, text, webAddress, type ReviewState } from './contract'
import { flag } from './discussions'

const REASONS = ['behind', 'rebasing', 'checking', 'pipeline_running', 'pipeline_failed', 'conflicts', 'draft', 'other'] as const
export type Why = (typeof REASONS)[number]

export type Pipeline = { state: 'running' | 'passed' | 'failed'; url: string | null }

export type Choice = { on: boolean; fixed: boolean }

export type Merging = {
  version: string
  state: ReviewState
  me: string
  may_merge: boolean
  blocked: { why: Why; said: string | null } | null
  pipeline: Pipeline | null
  behind: number | null
  delete_branch: Choice
  squash: Choice
  merged: { by: string; at: string } | null
  failed: string | null
}

export type Choices = { delete_branch: boolean; squash: boolean }

const isThere = (value: unknown) => value !== undefined && value !== null

const sentence = (value: unknown) => (typeof value === 'string' && value.trim()) || null

function readChoice(data: unknown): Choice {
  const from = fields(data)
  return { on: flag(from, 'on'), fixed: flag(from, 'fixed') }
}

function readBlocked(data: unknown): Merging['blocked'] {
  const from = fields(data)
  return { why: oneOf(from.why, REASONS) ?? 'other', said: sentence(from.said) }
}

function readPipeline(data: unknown): Pipeline | null {
  const from = fields(data)
  const state = oneOf(from.state, ['running', 'passed', 'failed'])
  return state && { state, url: (typeof from.url === 'string' && webAddress(from.url)?.href) || null }
}

function readMerged(data: unknown): Merging['merged'] {
  const from = fields(data)
  return { by: text(from, 'by'), at: text(from, 'at') }
}

export function readMerging(data: unknown): Merging {
  const from = fields(data)
  const state = oneOf(from.state, ['open', 'draft', 'merged', 'closed'])
  if (!state) throw new Nonsense()
  return {
    version: text(from, 'version'),
    state,
    me: text(from, 'me'),
    may_merge: flag(from, 'may_merge'),
    blocked: isThere(from.blocked) ? readBlocked(from.blocked) : null,
    pipeline: isThere(from.pipeline) ? readPipeline(from.pipeline) : null,
    behind: count(from.behind),
    delete_branch: readChoice(from.delete_branch),
    squash: readChoice(from.squash),
    merged: isThere(from.merged) ? readMerged(from.merged) : null,
    failed: sentence(from.failed),
  }
}

export type Reason = { text: string; tone: 'blue' | 'peach' | 'rose' | 'neutral'; link: string | null; isLong: boolean }

export const countCommits = (commits: number) => `${commits} ${commits === 1 ? 'commit' : 'commits'}`

export const behindBy = (behind: number | null, target: string) => (behind ? `${countCommits(behind)} behind ${target}` : `Behind ${target}`)

export function reasonOf({ blocked, behind, pipeline }: Merging, target: string, service: string): Reason | null {
  if (!blocked) return null
  const short = (words: string, tone: Reason['tone'], link: string | null = null) => ({ text: words, tone, link, isLong: false })
  switch (blocked.why) {
    case 'behind':
      return short(behindBy(behind, target), 'peach')
    case 'rebasing':
      return short('Being rebased', 'blue')
    case 'checking':
      return short(`${service} is still checking`, 'blue')
    case 'pipeline_running':
      return short('Pipeline running', 'blue', pipeline?.url)
    case 'pipeline_failed':
      return short('Pipeline failed', 'rose', pipeline?.url)
    case 'conflicts':
      return short(`Conflicts with ${target}`, 'rose')
    case 'draft':
      return short('Still a draft', 'neutral')
    case 'other':
      return { text: blocked.said ?? `It can’t be merged now. Look in ${service} for the reason.`, tone: 'neutral', link: null, isLong: true }
  }
}

const OFTEN_MS = 3_000
const WHILE_PIPELINE_RUNS_MS = 10_000

export function askAgainAfter(merging: Merging | null, usualMs: number): number {
  const why = merging?.blocked?.why
  if (why === 'rebasing' || why === 'checking') return OFTEN_MS
  return why === 'pipeline_running' ? WHILE_PIPELINE_RUNS_MS : usualMs
}
