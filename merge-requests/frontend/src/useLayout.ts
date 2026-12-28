import { useCallback, useState, useSyncExternalStore } from 'react'

export type Layout = 'unified' | 'split'

const KEY = 'brxsys.merge-requests.layout'

function remembered(): Layout {
  try {
    return localStorage.getItem(KEY) === 'split' ? 'split' : 'unified'
  } catch {
    return 'unified'
  }
}

/** How the changes are laid out. Smaller screens have only one way, whatever was chosen. */
export function useLayout() {
  const [chosen, setChosen] = useState(remembered)
  const small = useMedia('(width < 960px)')
  const phone = useMedia('(width < 640px)')
  const choose = (layout: Layout) => {
    setChosen(layout)
    try {
      localStorage.setItem(KEY, layout)
    } catch {
      // It's still what this page shows.
    }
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
