/** Scrolls a row that scrolls sideways to one of its items. Only the row: `scrollIntoView` would move
 * the page too. */
export function scrollIntoRow(row: HTMLElement, item: Element) {
  const view = row.getBoundingClientRect()
  const box = item.getBoundingClientRect()
  if (box.left < view.left) row.scrollLeft += box.left - view.left
  else if (box.right > view.right) row.scrollLeft += box.right - view.right
}
