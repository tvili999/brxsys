export type LinkOwner = { issuer: string; account: string }

export function linkOwner(link: string): LinkOwner {
  const [, label = '', query = ''] = /^otpauth:\/\/[^/?]*\/?([^?]*)\??(.*)$/i.exec(link.trim()) ?? []
  const [, prefix = '', account] = /^(?:([^:]*):)?(.*)$/s.exec(decoded(label)) ?? ['', '', '']
  const issuer = new URLSearchParams(query).get('issuer')?.trim()
  return { issuer: issuer || prefix.trim(), account: account.trim() }
}

function decoded(label: string): string {
  try {
    return decodeURIComponent(label)
  } catch {
    return label
  }
}
