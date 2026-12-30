import type { Entry, Folder } from '../api'
import type { FolderNode, Tree } from './tree'

export const folder = (id: number, name: string, parent_id: number | null = null): Folder => ({ id, name, parent_id })

export const entry = (name: string, folder_id: number | null = null, more: Partial<Entry> = {}): Entry => ({
  id: name,
  name,
  shared: true,
  overridden: false,
  folder_id,
  description: '',
  fields: [],
  created_at: '',
  updated_at: '',
  ...more,
})

export const show = ({ folders, entries }: Tree | FolderNode): unknown[] => [
  ...folders.map((node) => ({ [node.name]: show(node) })),
  ...entries.map(({ name }) => name),
]
