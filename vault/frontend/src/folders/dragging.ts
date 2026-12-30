import type { Entry } from '../api'
import { countOf, isOutside } from './moving'
import { canMoveInto, type FolderNode } from './tree'

export type Dragged = { kind: 'folder'; folder: FolderNode } | { kind: 'secrets'; secrets: Entry[] }

export function draggedWith(secret: Entry, selected: Entry[]): Dragged {
  const isSelected = selected.some(({ id }) => id === secret.id)
  return { kind: 'secrets', secrets: isSelected ? selected : [secret] }
}

export function canDropInto(dragged: Dragged | null, target: FolderNode | null): boolean {
  if (!dragged) return false
  return dragged.kind === 'folder' ? canMoveInto(dragged.folder, target) : isOutside(dragged.secrets, target)
}

export const nameOf = (dragged: Dragged) =>
  dragged.kind === 'folder' ? `“${dragged.folder.name}”` : countOf(dragged.secrets)
