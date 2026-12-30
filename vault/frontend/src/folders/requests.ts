import { api, type Entry, type Folder } from '../api'
import type { FolderNode } from './tree'

export const moveSecrets = (secrets: Entry[], folder_id: number | null) =>
  api('entries/move', { method: 'POST', body: { ids: secrets.map(({ id }) => id), folder_id } })

export const createFolder = (name: string, parent: FolderNode | null) =>
  api<Folder>('folders', { method: 'POST', body: { name, parent_id: parent?.id ?? null } })

export const moveFolder = (folder: FolderNode, parent: FolderNode | null) =>
  api<Folder>(`folders/${folder.id}`, { method: 'PATCH', body: { parent_id: parent?.id ?? null } })
