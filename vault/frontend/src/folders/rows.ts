const ROW = '[data-tree-row]'

export const folderRow = (id: number) => `folder-${id}`
export const secretRow = (id: string) => `secret-${id}`

const rowsOf = (tree: HTMLElement) => [...tree.querySelectorAll<HTMLElement>(ROW)]

export function focusRow(tree: HTMLElement, row: string | null) {
  const rows = rowsOf(tree)
  const target = rows.find((element) => element.dataset.treeRow === row) ?? rows[0]
  if (!target) return
  target.focus({ preventScroll: true })
  scrollFrameTo(target)
}

function scrollFrameTo(element: HTMLElement) {
  const { top, bottom } = element.getBoundingClientRect()
  if (top < 0) window.scrollBy(0, top)
  else if (bottom > window.innerHeight) window.scrollBy(0, bottom - window.innerHeight)
}

export function moveWithKey(tree: HTMLElement, key: string): boolean {
  const focused = document.activeElement
  if (!(focused instanceof HTMLElement) || !focused.matches(ROW)) return false
  const target = keyTarget(tree, focused, key)
  if (!target) return false
  if (target === 'toggle') {
    focused.click()
    return true
  }
  target.focus({ preventScroll: true })
  scrollFrameTo(target)
  return true
}

function keyTarget(tree: HTMLElement, focused: HTMLElement, key: string): HTMLElement | 'toggle' | undefined {
  const rows = rowsOf(tree)
  const at = rows.indexOf(focused)
  const expanded = focused.getAttribute('aria-expanded')
  switch (key) {
    case 'ArrowDown':
      return rows[at + 1]
    case 'ArrowUp':
      return rows[at - 1]
    case 'Home':
      return rows[0]
    case 'End':
      return rows.at(-1)
    case 'ArrowRight':
      if (expanded === null) return undefined
      return expanded === 'true' ? firstRowInside(focused) : 'toggle'
    case 'ArrowLeft':
      return expanded === 'true' ? 'toggle' : rowAround(focused)
  }
}

const firstRowInside = (row: HTMLElement) =>
  row.closest('li')?.querySelector<HTMLElement>(`:scope > ul ${ROW}`) ?? undefined

const rowAround = (row: HTMLElement) =>
  row.closest('li')?.parentElement?.closest('li')?.querySelector<HTMLElement>(ROW) ?? undefined
