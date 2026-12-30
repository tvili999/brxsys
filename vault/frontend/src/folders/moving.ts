import type { Entry, Folder } from '../api'
import { withAncestors, type FolderNode } from './tree'

export const countOf = (secrets: Entry[]) => `${secrets.length} ${secrets.length === 1 ? 'secret' : 'secrets'}`

export const isOutside = (secrets: Entry[], target: FolderNode | null) =>
  secrets.some(({ folder_id }) => folder_id !== (target?.id ?? null))

export type Place = { id: number | null; path: string | null; around: FolderNode[] }

export const placeOf = (folder: FolderNode | null): Place => ({
  id: folder?.id ?? null,
  path: folder?.path ?? null,
  around: withAncestors(folder?.parent ?? null),
})

export const placeIn = (parent: FolderNode | null, { id, name }: Folder): Place => ({
  id,
  path: parent ? `${parent.path}/${name}` : name,
  around: withAncestors(parent),
})

export const movedTo = (what: string, { path }: Place) => `${what} moved to ${path ?? 'the top level'}`
