import type { Tree } from './tree'

export type PickedFolder = number | null | 'untouched'

const isGone = (picked: PickedFolder, tree: Tree) => typeof picked === 'number' && !tree.byId.has(picked)

export function chosenFolder(picked: PickedFolder, tree: Tree, saved: number | null): number | null {
  return picked === 'untouched' || isGone(picked, tree) ? saved : picked
}

export function folderToSave(picked: PickedFolder, tree: Tree): number | null | undefined {
  return picked === 'untouched' || isGone(picked, tree) ? undefined : picked
}
