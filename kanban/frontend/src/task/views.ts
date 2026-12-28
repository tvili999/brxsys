import type { TaskViewContext } from '@brxsys/client'
import type { PackageView, TaskDetail } from '../api'
import type { Tab, ViewTab } from '../route'

export const tabOf = (view: PackageView): ViewTab => `view/${view.package}/${view.name}`

/** The views a task has a tab for: those whose needed metadata it has. */
export const viewsFor = (views: PackageView[], metadata: Record<string, string>) =>
  views.filter(({ needs }) => needs.every((name) => Object.hasOwn(metadata, name)))

/** What a view's page may know of the task: of its metadata, only what the view needs. */
export function contextFor({ needs }: PackageView, { id, board_id, title, metadata }: TaskDetail): TaskViewContext {
  const known = needs.filter((name) => Object.hasOwn(metadata, name))
  return { task: { id, board_id, title }, metadata: Object.fromEntries(known.map((name) => [name, metadata[name]])) }
}

/**
 * The views whose pages are loaded, in the order they were opened: moving an iframe among the others
 * would load it again. The same list when nothing changed.
 */
export function withOpen(opened: ViewTab[], there: ViewTab[], open: Tab): ViewTab[] {
  const kept = opened.filter((tab) => there.includes(tab))
  const added = there.find((tab) => tab === open && !kept.includes(tab))
  if (added) return [...kept, added]
  return kept.length === opened.length ? opened : kept
}
