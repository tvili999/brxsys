import { headingOf, linkedFile, linkedPage, safeHref } from '../links'
import { openFile } from '../preview'

/** Opens what a link of the text goes to: a page, a stored file or an address. */
export function openLink(href: string, name: string, openPage: (id: number, heading: string | null) => void) {
  const page = linkedPage(href)
  const file = linkedFile(href)
  if (page !== null) openPage(page, headingOf(href))
  else if (file !== null) openFile(file, name)
  else if (safeHref(href) !== null) window.open(href, '_blank', 'noopener,noreferrer')
}
