import { useCallback, useState, useSyncExternalStore } from 'react'
import { browserStorage, FORMER, OURS, type Kept } from './kept'

export type Layout = 'unified' | 'split'

const KEY = `${OURS}layout`
const FORMER_KEY = `${FORMER}layout`

/** The layout that was chosen before, also under the package's former name. */
export function readLayout(kept: Kept | null): Layout {
  try {
    const former = kept?.getItem(FORMER_KEY)
    const chosen = kept?.getItem(KEY) ?? former
    if (chosen !== 'split' && chosen !== 'unified') return 'unified'
    if (former) keepLayout(kept, chosen)
    return chosen
  } catch {
    return 'unified'
  }
}

export function keepLayout(kept: Kept | null, layout: Layout) {
  try {
    kept?.setItem(KEY, layout)
    kept?.removeItem(FORMER_KEY)
  } catch {
    // It's still what this page shows.
  }
}

/** How the changes are laid out. Smaller screens have only one way, whatever was chosen. */
export function useLayout() {
  const [chosen, setChosen] = useState(() => readLayout(browserStorage()))
  const small = useMedia('(width < 960px)')
  const phone = useMedia('(width < 640px)')
  const choose = (layout: Layout) => {
    setChosen(layout)
    keepLayout(browserStorage(), layout)
  }
  return { layout: small ? 'unified' : chosen, small, phone, choose } as const
}

function useMedia(query: string): boolean {
  const subscribe = useCallback(
    (onChange: () => void) => {
      const media = window.matchMedia(query)
      media.addEventListener('change', onChange)
      return () => media.removeEventListener('change', onChange)
    },
    [query],
  )
  return useSyncExternalStore(subscribe, () => window.matchMedia(query).matches)
}
