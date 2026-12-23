import { useSyncExternalStore } from 'react'

// A tiny History API router for the app's few routes. Routes are paths from where the system serves
// the app, which the page's <base> says (the backend, or the dev server, sets it): /env/desk is
// /pkg/computer-use/env/desk. The system's shell follows the URL, so it shows the right place.

const NAVIGATE_EVENT = 'computer-use:navigate'

/** Where the app is served, ending with a slash. */
const ROOT = new URL(document.baseURI).pathname

function subscribe(onChange: () => void) {
  window.addEventListener('popstate', onChange)
  window.addEventListener(NAVIGATE_EVENT, onChange)
  return () => {
    window.removeEventListener('popstate', onChange)
    window.removeEventListener(NAVIGATE_EVENT, onChange)
  }
}

function currentRoute() {
  const { pathname, search } = window.location
  return (pathname.startsWith(ROOT) ? `/${pathname.slice(ROOT.length)}` : pathname) + search
}

/** The current route with its query, e.g. `/env/desk?session=12`; re-renders on navigation and on back/forward. */
export function useRoute(): string {
  return useSyncExternalStore(subscribe, currentRoute)
}

/** Goes to `route`, in a new history entry or (with `replace`) in place of the current one. */
export function navigate(route: string, { replace = false }: { replace?: boolean } = {}) {
  if (route === currentRoute()) return
  const url = ROOT + route.replace(/^\//, '')
  if (replace) window.history.replaceState(null, '', url)
  else window.history.pushState(null, '', url)
  window.dispatchEvent(new Event(NAVIGATE_EVENT))
}
