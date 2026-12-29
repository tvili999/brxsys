import { useCallback, useEffect, useState } from 'react'

/** The task page's tabs, in their order. The first is the one a task opens with. */
export const TABS = ['comments', 'activity', 'execution'] as const
export type OwnTab = (typeof TABS)[number]
/** Another package's page as a tab, by its place in the address: `view/<package>/<name>`. */
export type ViewTab = `view/${string}/${string}`
export type Tab = OwnTab | ViewTab

export const isViewTab = (tab: Tab): tab is ViewTab => tab.startsWith('view/')

/**
 * Where the page is. The shell keeps it in its URL.
 * - A board: `#/board/<id>`.
 * - A task: `#/board/<id>/task/<id>/<tab>`, and in the execution tab `/<run id>[/<step id>]` after
 *   it. Links from before the tabs end at the task's id. A tab from another package is
 *   `view/<package>/<name>`.
 * - A board's automations: `#/board/<id>/automations[/<column id>]`.
 */
export type Route = {
  board: number | null
  task: number | null
  /** The task's open tab; Comments when left out. */
  tab?: Tab
  /** The execution tab's run, and the run's step. */
  run?: number | null
  step?: number | null
  automations?: boolean
  column?: number | null
}

const idOf = (part: string | undefined) => (part && /^\d+$/.test(part) ? Number(part) : null)

/** The route of an address. What it doesn't know is left out, so it opens what's nearest. */
export function parseRoute(hash: string): Route {
  const match = /^#\/board\/(\d+)(?:\/task\/(\d+)([^?]*)|\/(automations)(?:\/(\d+))?)?/.exec(hash)
  const route: Route = {
    board: match ? Number(match[1]) : null,
    task: match?.[2] ? Number(match[2]) : null,
    automations: Boolean(match?.[4]),
    column: match?.[5] ? Number(match[5]) : null,
  }
  if (route.task === null) return route
  const [, name, run, step] = (match?.[3] ?? '').split('/')
  const isView = name === 'view' && /^[\w.-]+$/.test(run ?? '') && /^[\w-]+$/.test(step ?? '')
  route.tab = isView ? `view/${run}/${step}` : (TABS.find((tab) => tab === name) ?? TABS[0])
  if (route.tab === 'execution') {
    route.run = idOf(run)
    route.step = route.run === null ? null : idOf(step)
  }
  return route
}

/** A route's address, which always names a task's tab. */
export function routeHash(route: Route): string {
  if (route.board === null) return ''
  const board = `#/board/${route.board}`
  if (route.automations) return `${board}/automations${route.column ? `/${route.column}` : ''}`
  if (route.task === null) return board
  const tab = route.tab ?? TABS[0]
  const parts = [board, 'task', route.task, tab]
  if (tab === 'execution' && route.run) {
    parts.push(route.run)
    if (route.step) parts.push(route.step)
  }
  return parts.join('/')
}

export function useRoute() {
  const [route, setRoute] = useState(() => parseRoute(window.location.hash))
  useEffect(() => {
    const onChange = () => setRoute(parseRoute(window.location.hash))
    window.addEventListener('hashchange', onChange)
    return () => window.removeEventListener('hashchange', onChange)
  }, [])
  /** Goes to a board or task; `replace` doesn't add a history entry. */
  const navigate = useCallback((next: Route, replace = false) => {
    const hash = routeHash(next)
    if (hash !== window.location.hash) {
      const url = hash || window.location.pathname + window.location.search
      if (replace) history.replaceState(null, '', url)
      else history.pushState(null, '', url)
      setRoute(next)
    }
  }, [])
  // A link without a tab, or with an unknown one, gets the address of the tab it opened. From the
  // address: the page's own effects, which run first, may have gone on from `route`.
  useEffect(() => {
    if (route.task !== null) navigate(parseRoute(window.location.hash), true)
  }, [route, navigate])
  return [route, navigate] as const
}
