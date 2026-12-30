import { useRef, useState, type DragEvent } from 'react'
import { errorMessage, type Entry } from '../api'
import { canDropInto, draggedWith, nameOf, type Dragged } from './dragging'
import { placeOf, type Place } from './moving'
import { moveFolder, moveSecrets } from './requests'
import type { FolderNode, Tree } from './tree'

const TOP = 'top'

type Options = {
  tree: Tree
  selected: Entry[]
  reload: () => Promise<void>
  onMoved: (dragged: Dragged, place: Place) => void
  onFailed: (dragged: Dragged, reason: string) => void
}

export function useDrag({ tree, selected, reload, onMoved, onFailed }: Options) {
  const [dragged, setDragged] = useState<Dragged | null>(null)
  const [over, setOver] = useState<number | typeof TOP | null>(null)
  const running = useRef(false)

  const end = () => {
    setDragged(null)
    setOver(null)
  }

  const move = async (dragged: Dragged, target: FolderNode | null) => {
    if (running.current) return
    running.current = true
    try {
      if (dragged.kind === 'folder') await moveFolder(dragged.folder, target)
      else await moveSecrets(dragged.secrets, target?.id ?? null)
      await reload()
      onMoved(dragged, placeOf(target))
    } catch (err) {
      onFailed(dragged, errorMessage(err))
      await reload()
    } finally {
      running.current = false
    }
  }

  const source = (what: () => Dragged) => ({
    draggable: true,
    onDragStart: (event: DragEvent) => {
      const starting = what()
      event.dataTransfer.effectAllowed = 'move'
      event.dataTransfer.setData('text/plain', nameOf(starting))
      setDragged(starting)
    },
    onDragEnd: end,
  })

  const inTree = (folder: FolderNode) => tree.byId.get(folder.id) ?? folder

  const target = (shown: FolderNode | null) => {
    const folder = shown && inTree(shown)
    const canDrop = canDropInto(dragged, folder)
    return {
      onDragOver: (event: DragEvent) => {
        if (!canDrop) return
        event.preventDefault()
        event.dataTransfer.dropEffect = 'move'
        setOver(folder?.id ?? TOP)
      },
      onDragLeave: (event: DragEvent) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setOver(null)
      },
      onDrop: (event: DragEvent) => {
        event.preventDefault()
        if (dragged && canDrop) void move(dragged, folder)
        end()
      },
    }
  }

  return {
    dragged,
    canDropOnTop: canDropInto(dragged, null),
    isOver: (folder: FolderNode | null) => over === (folder?.id ?? TOP),
    isDragged: (item: FolderNode | Entry) =>
      dragged?.kind === 'folder'
        ? dragged.folder.id === item.id
        : (dragged?.secrets.some(({ id }) => id === item.id) ?? false),
    folderSource: (folder: FolderNode) => source(() => ({ kind: 'folder', folder: inTree(folder) })),
    secretSource: (secret: Entry) => source(() => draggedWith(secret, selected)),
    target,
  }
}

export type Drag = ReturnType<typeof useDrag>
