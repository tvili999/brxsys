/** Without the scheme, as people say it: `gitlab.example.com`. */
export const shortAddress = (address: string) => address.replace(/^https?:\/\//, '').replace(/\/$/, '')

/** GitLab's page to create a token, filled in. */
export const newTokenPage = (address: string) => `${address}-/user_settings/personal_access_tokens?name=brxsys&scopes=api`

/** Whether what's typed is another address than the server's. The accounts don't survive that. */
export function isOtherAddress(typed: string, address: string): boolean {
  try {
    const url = new URL(typed.trim())
    return `${url.origin}${url.pathname.replace(/\/+$/, '')}/` !== address
  } catch {
    return true
  }
}

/** What the connect page was opened with: the server, and what's wrong with the token there was. */
export function readQuery(search: string): { server: number; why: string | null } {
  const query = new URLSearchParams(search)
  const sentences: Record<string, string> = {
    expired: 'Your token has expired.',
    revoked: 'Your token was revoked.',
    unknown: 'GitLab doesn’t take your token any more.',
    scope: 'Your token may not do enough.',
  }
  const why = query.get('why') ?? ''
  return { server: Number(query.get('server')), why: Object.hasOwn(sentences, why) ? sentences[why] : null }
}

/** When a token ends. `day` is as GitLab says it, e.g. `2027-03-01`: it doesn't work from then on. */
export function expiry(day: string | null, now = new Date()): { text: string; soon: boolean } {
  if (!day) return { text: 'It isn’t known when its token expires', soon: false }
  const at = new Date(`${day}T00:00:00Z`)
  if (Number.isNaN(at.getTime())) return { text: `Its token expires on ${day}`, soon: false }
  const date = at.toLocaleDateString('en-GB', { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' })
  const days = (at.getTime() - now.getTime()) / 86_400_000
  return days <= 0 ? { text: `Its token expired on ${date}`, soon: true } : { text: `Its token expires on ${date}`, soon: days < 14 }
}
