/** The desktop's share of the width, between these, as a fraction. */
export const MIN_SPLIT = 0.2
export const MAX_SPLIT = 0.8
export const DEFAULT_SPLIT = 0.62
/** How far an arrow key moves the divider. */
export const SPLIT_STEP = 0.05

const KEY = 'computer-use:split'

export function clampSplit(value: number) {
  if (!Number.isFinite(value)) return DEFAULT_SPLIT
  return Math.min(MAX_SPLIT, Math.max(MIN_SPLIT, value))
}

/** The divider where the user left it, on any environment. */
export function loadSplit(): number {
  try {
    const saved = window.localStorage.getItem(KEY)
    return saved === null ? DEFAULT_SPLIT : clampSplit(Number(saved))
  } catch {
    return DEFAULT_SPLIT
  }
}

export function saveSplit(value: number) {
  try {
    window.localStorage.setItem(KEY, String(clampSplit(value)))
  } catch {
    // Storage is off: it's only not kept.
  }
}

/** The split for a pointer at `x` in a box from `left` that's `width` wide. */
export function splitAt(x: number, left: number, width: number) {
  return width > 0 ? clampSplit((x - left) / width) : DEFAULT_SPLIT
}
