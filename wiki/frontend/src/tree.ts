import type { TreePage } from './api'

/** The pages by id and by parent, each level in order. */
export class Tree {
  readonly pages: TreePage[]
  private readonly byId = new Map<number, TreePage>()
  private readonly byParent = new Map<number | null, TreePage[]>()

  /** `pages` in the tree's order, as the backend lists them. */
  constructor(pages: TreePage[]) {
    this.pages = pages
    for (const page of pages) {
      this.byId.set(page.id, page)
      const siblings = this.byParent.get(page.parent_id)
      if (siblings) siblings.push(page)
      else this.byParent.set(page.parent_id, [page])
    }
  }

  get(id: number | null) {
    return id === null ? undefined : this.byId.get(id)
  }

  children(parent: number | null): TreePage[] {
    return this.byParent.get(parent) ?? []
  }

  /** The pages a page is under, from the top. */
  path(id: number): TreePage[] {
    const path: TreePage[] = []
    let page = this.get(this.get(id)?.parent_id ?? null)
    while (page) {
      path.unshift(page)
      page = this.get(page.parent_id)
    }
    return path
  }

  /** Whether a page is `ancestor` or somewhere under it. */
  isWithin(id: number | null, ancestor: number): boolean {
    return id !== null && (id === ancestor || this.path(id).some((page) => page.id === ancestor))
  }

  /** How many pages are under a page, at any depth. */
  countUnder(id: number): number {
    return this.children(id).reduce((sum, child) => sum + 1 + this.countUnder(child.id), 0)
  }
}

/** Where a page can go: under a parent, at an index that doesn't count the page itself. */
export type Place = { parent: number | null; index: number }

/** The part of a row something is held over: its upper edge, its middle or its lower edge. */
export type Zone = 'before' | 'inside' | 'after'

export function zoneAt(offset: number, height: number): Zone {
  if (offset < height * 0.25) return 'before'
  return offset > height * 0.75 ? 'after' : 'inside'
}

/**
 * Where `dragged` lands when it's dropped on a zone of `over`'s row; null where it can't go: into
 * itself or its own subpages. Below a page whose subpages are shown means before the first of
 * them, as that's where the line is drawn.
 */
export function dropPlace(tree: Tree, dragged: number, over: number, zone: Zone, open: boolean): Place | null {
  const target = tree.get(over)
  if (!target || tree.isWithin(over, dragged)) return null
  const others = (parent: number | null) => tree.children(parent).filter((page) => page.id !== dragged)
  const inside = others(over)
  if (zone === 'inside') return { parent: over, index: inside.length }
  if (zone === 'after' && open && inside.length) return { parent: over, index: 0 }
  const index = others(target.parent_id).findIndex((page) => page.id === over)
  return { parent: target.parent_id, index: zone === 'before' ? index : index + 1 }
}

/** Pixels a level is set in by, and how many levels get that much. */
const INDENT = 16
const FULL_LEVELS = 5

/** How far a row at `depth` is set in: less and less from the fifth level on and never more than 130px, so
 * the names of deeply nested pages keep room. */
export function indent(depth: number): number {
  if (depth <= FULL_LEVELS) return depth * INDENT
  const more = depth - FULL_LEVELS
  return Math.round(FULL_LEVELS * INDENT + (50 * more) / (more + 6))
}
