import { useCallback, useSyncExternalStore } from 'react'

/** The kit's phone breakpoint (see ui-kit's tokens.css). */
export const PHONE_MEDIA = '(width < 640px)'

/** Under the kit's tablet breakpoint the tree and a page's history are panels over the page (see index.css). */
export const NARROW_MEDIA = '(width < 960px)'

/** Where the page has room for the threads beside its text. Under it, one opens over the page. */
export const THREADS_MEDIA = '(width >= 1200px)'

/** Whether a media query matches, following its changes (a rotation, a resized frame). */
export function useMedia(query: string) {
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
