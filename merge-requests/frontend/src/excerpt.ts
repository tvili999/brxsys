import { webAddress } from './contract'

/** Where a link in a comment leads, or null when that's nowhere. Relative ones are under the base. */
export function linkIn(base: string, href: string | undefined): string | null {
  const text = href?.trim()
  if (!text || text.startsWith('#')) return null
  if (/^mailto:/i.test(text)) return text
  if (/^[a-z][a-z\d+.-]*:/i.test(text)) return webAddress(text)?.href ?? null
  if (text.startsWith('//')) return webAddress(`https:${text}`)?.href ?? null
  return base ? (webAddress(`${base.replace(/\/+$/, '')}/${text.replace(/^\/+/, '')}`)?.href ?? null) : null
}

const LENGTH = 200

/** The start of a comment in one line, without its Markdown. */
export function excerpt(body: string): string {
  const text = body
    .slice(0, LENGTH * 4)
    .replace(/^\s*(```|~~~).*$/gm, ' ')
    .replace(/!?\[([^\]]*)\]\([^)\s]*(?:\s[^)]*)?\)/g, '$1')
    .replace(/^\s*(?:>\s?|#{1,6}\s|[-*+]\s(?:\[[ xX]\]\s)?|\d+[.)]\s)/gm, '')
    .replace(/(\*\*|__|~~|`)(?=\S)(.+?)\1/g, '$2')
    .replace(/\s+/g, ' ')
    .trim()
  return text.length > LENGTH ? `${text.slice(0, LENGTH)}…` : text
}
