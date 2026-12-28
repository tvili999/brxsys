import type { TaskViewContext } from '@brxsys/client'
import type { PackageView, TaskDetail } from '../api'

/** The views a task has a tab for: those whose needed metadata it has. */
export const viewsFor = (views: PackageView[], metadata: Record<string, string>) =>
  views.filter(({ needs }) => needs.every((name) => Object.hasOwn(metadata, name)))

/** What a view's page may know of the task: of its metadata, only what the view needs. */
export function contextFor({ needs }: PackageView, { id, board_id, title, metadata }: TaskDetail): TaskViewContext {
  const known = needs.filter((name) => Object.hasOwn(metadata, name))
  return { task: { id, board_id, title }, metadata: Object.fromEntries(known.map((name) => [name, metadata[name]])) }
}
