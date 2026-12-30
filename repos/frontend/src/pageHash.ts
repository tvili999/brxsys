export type Place = { address: string; commit: string | null }

function decoded(value: string): string {
  try {
    return decodeURIComponent(value)
  } catch {
    return value
  }
}

export function readHash(hash: string): Place {
  const whole = hash.replace(/^#/, '')
  const [, address, commit] = /^(.*)&commit=([^&]+)$/.exec(whole) ?? [null, whole, null]
  return { address: decoded(address), commit: commit && decoded(commit) }
}

export function writeHash({ address, commit }: Place): string {
  const start = encodeURIComponent(address)
  return commit === null ? start : `${start}&commit=${encodeURIComponent(commit)}`
}
