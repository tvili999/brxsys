/** The backend's limit of a value, in characters. */
const MAX_VALUE = 2000

/** What's wrong with a name for a new value, if anything; `taken` are the names the task has. */
export function nameProblem(name: string, taken: string[]): string | null {
  if (!name) return 'Give it a name.'
  if (!/^[a-z0-9_.-]{1,64}$/.test(name)) return 'A name is at most 64 characters of a–z, 0–9, “_”, “-” and “.”.'
  // An address can't end in these.
  if (name === '.' || name === '..') return 'A name can’t be just “.” or “..”.'
  return taken.includes(name) ? `There’s already a value named “${name}”.` : null
}

export function valueProblem(value: string): string | null {
  if (!value.trim()) return 'Give it a value.'
  // As the backend counts, which takes an emoji for one character.
  const length = [...value].length
  return length > MAX_VALUE ? `A value is at most ${MAX_VALUE.toLocaleString('en')} characters; this has ${length.toLocaleString('en')}.` : null
}

/** Whether a value is shown as a link. Nothing but an http(s) address may be. */
export const isAddress = (value: string) => /^https?:\/\/[^\s/]\S*$/i.test(value) && URL.canParse(value)

/** An address as it's shown: a long one by its end, as that's the part that tells values apart. */
export function shortAddress(address: string): string {
  const [, path, rest] = /^https?:\/\/([^?#]*)(.*)$/i.exec(address) ?? [null, address, '']
  const parts = path.replace(/\/$/, '').split('/')
  const whole = parts.join('/') + rest
  return whole.length <= 24 || parts.length < 3 ? whole : `…/${parts.slice(-2).join('/')}${rest}`
}
