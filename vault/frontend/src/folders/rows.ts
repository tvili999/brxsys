const ROW = '[data-tree-row]'
const CHECK = '[data-tree-check]'

export const folderRow = (id: number) => `folder-${id}`
export const secretRow = (id: string) => `secret-${id}`

const rowsOf = (tree: HTMLElement) => [...tree.querySelectorAll<HTMLElement>(ROW)]

export function focusRow(tree: HTMLElement, ...wanted: (string | null)[]) {
  const rows = rowsOf(tree)
  const shown = wanted.map((row) => rows.find((element) => element.dataset.treeRow === row))
  const target = shown.find((element) => element !== undefined) ?? rows[0]
  if (!target) return
  target.focus({ preventScroll: true })
  scrollFrameTo(target)
}

function scrollFrameTo(element: HTMLElement) {
  const { top, bottom } = element.getBoundingClientRect()
  const visibleBottom = window.innerHeight - heightCoveredBelow()
  if (top < 0) window.scrollBy(0, top)
  else if (bottom > visibleBottom) window.scrollBy(0, bottom - visibleBottom)
}

function heightCoveredBelow() {
  return Number.parseFloat(getComputedStyle(document.documentElement).scrollPaddingBottom) || 0
}

export function moveWithKey(tree: HTMLElement, key: string): boolean {
  const focused = document.activeElement
  if (!(focused instanceof HTMLElement)) return false
  const target = focused.matches(ROW) ? keyTarget(tree, focused, key) : checkTarget(tree, focused, key)
  if (!target) return false
  if (target === 'toggle') {
    focused.click()
    return true
  }
  target.focus({ preventScroll: true })
  scrollFrameTo(target)
  return true
}

function checkTarget(tree: HTMLElement, focused: HTMLElement, key: string): HTMLElement | undefined {
  const checks = [...tree.querySelectorAll<HTMLElement>(CHECK)]
  const at = checks.indexOf(focused)
  if (at < 0) return undefined
  if (key === 'ArrowDown') return checks[at + 1]
  if (key === 'ArrowUp') return checks[at - 1]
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
