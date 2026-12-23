/** What's wrong with an ordinary entry's name, as the vault checks it. */
export function nameProblem(name: string): string | null {
  if (!name) return 'Give it a name'
  if (name.startsWith('tmp-')) return 'Names starting with tmp- are for temporary entries'
  if (name.length > 64) return 'Use at most 64 characters'
  if (!/^[a-z0-9]+(-[a-z0-9]+)*$/.test(name)) {
    return 'Use only lowercase letters and digits, with single dashes between them'
  }
  return null
}

/** As the vault says it. */
export const takenProblem = (name: string) => `There’s already a shared entry named ${name}`
