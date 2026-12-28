/** How long after a click another at the same place is its double click, in ms, and how far it may be, in px. */
const DOUBLE_MS = 500
const NEAR = 8

/**
 * Keeps the second click of a double click from what comes out under a dialog that the first one
 * closes. A click anywhere else is let through, and so is one from the keyboard, which has no place.
 */
export function dropSecondClick({ detail, clientX, clientY }: { detail: number; clientX: number; clientY: number }) {
  if (!detail) return
  const types = ['pointerdown', 'mousedown', 'click', 'dblclick'] as const
  const drop = (event: MouseEvent) => {
    if (Math.abs(event.clientX - clientX) > NEAR || Math.abs(event.clientY - clientY) > NEAR) return
    event.preventDefault()
    event.stopImmediatePropagation()
  }
  for (const type of types) window.addEventListener(type, drop, true)
  window.setTimeout(() => {
    for (const type of types) window.removeEventListener(type, drop, true)
  }, DOUBLE_MS)
}
