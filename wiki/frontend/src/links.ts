/**
 * A page's link is by its id, so it keeps working after a rename or a move: `#/page/<id>` within
 * the wiki (in the pages' Markdown too), which the shell shows as `/pages/<package>/#/page/<id>`. With
 * `?at=<heading>` it goes to a heading (see anchors.ts).
 */
export const pageHash = (id: number, heading: string | null = null) => `#/page/${id}${heading === null ? '' : `?at=${encodeURIComponent(heading)}`}`

const HASH = /^#\/page\/(\d+)(?:\?at=([^?#]*))?$/

/** An id too large to be exact becomes the largest one that is: no page has either. */
export function pageOfHash(hash: string): number | null {
  const match = HASH.exec(hash)
  return match ? Math.min(Number(match[1]), Number.MAX_SAFE_INTEGER) : null
}

/** The heading a link to a page goes to, if any. */
export function headingOf(href: string): string | null {
  const heading = HASH.exec(href.slice(Math.max(href.indexOf('#'), 0)))?.[2]
  if (!heading) return null
  try {
    return decodeURIComponent(heading)
  } catch {
    return null
  }
}

/** What the wiki's own URL names: a page, the list of deleted ones, or nothing. */
export type Route = number | 'deleted' | null

const DELETED = '#/deleted'

/** A page with a wrong id is page 0, which there never is. */
export function routeOf(hash: string): Route {
  if (hash === DELETED) return 'deleted'
  return pageOfHash(hash) ?? (/^#\/page\/./.test(hash) ? 0 : null)
}

export const routeHash = (route: number | 'deleted', heading: string | null = null) => (route === 'deleted' ? DELETED : pageHash(route, heading))

type Place = Pick<Location, 'origin' | 'pathname'>

/** The package's name, from where this page is served: `/pkg/<name>/`. */
const packageName = (place: Place) => /^\/pkg\/([^/]+)\//.exec(place.pathname)?.[1]

/** A page's whole URL, in the shell. */
export function pageUrl(id: number, place: Place = window.location, heading: string | null = null): string {
  const name = packageName(place)
  return `${place.origin}${name ? `/pages/${name}/` : place.pathname}${pageHash(id, heading)}`
}

/** The page a link in the text goes to: `#/page/<id>`, or a whole URL as "Copy link" gives it. */
export function linkedPage(href: string | undefined, place: Place = window.location): number | null {
  if (!href) return null
  if (href.startsWith('#')) return pageOfHash(href)
  if (!href.startsWith(`${place.origin}/`)) return null
  const at = href.indexOf('#')
  if (at === -1) return null
  const path = href.slice(place.origin.length, at)
  const name = packageName(place)
  const here = name ? [`/pages/${name}/`, `/pages/${name}`, `/pkg/${name}/`] : [place.pathname]
  return here.includes(path) ? pageOfHash(href.slice(at)) : null
}

/** How the text links to a file, and how to tell such a link. */
export const fileHref = (id: number) => `api/files/${id}`

export function linkedFile(href: string | undefined): number | null {
  const match = /^(?:\.\/)?api\/files\/(\d+)$/.exec(href ?? '')
  return match ? Number(match[1]) : null
}

/** A name as a Markdown link's text: what would end the link early is escaped. */
export const linkText = (name: string) => name.replace(/[\\[\]]/g, '\\$&')

/** What a link's address may be to be opened: one with another scheme (`javascript:`) would run here. */
export function safeHref(href: string): string | null {
  // Browsers drop control characters from an address, also those within the scheme.
  const scheme = /^([a-z][a-z\d+.-]*):/i.exec(href.replace(/[\s\p{Cc}]+/gu, ''))?.[1].toLowerCase()
  return scheme === undefined || ['http', 'https', 'mailto', 'tel', 'xmpp', 'irc', 'ircs'].includes(scheme) ? href : null
}
