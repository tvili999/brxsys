import { linkOwner } from '../totp/linkOwner'
import { IMAGE_BEING_READ, needsNewValue, NEEDS_NEW_VALUE, rowProblem, type Row } from './row'

export type RowMessage = { kind: 'problem' | 'news' | 'hint'; text: string }

export function rowMessage(row: Row): RowMessage | null {
  switch (row.image.status) {
    case 'reading':
      return { kind: 'news', text: IMAGE_BEING_READ }
    case 'read':
      return { kind: 'news', text: whoseCode(row.image.link) }
    case 'failed':
      return { kind: 'problem', text: row.image.problem }
  }
  const problem = row.wasLeft ? rowProblem(row) : null
  if (problem) return { kind: 'problem', text: problem }
  return needsNewValue(row) ? { kind: 'hint', text: NEEDS_NEW_VALUE } : null
}

function whoseCode(link: string): string {
  const { issuer, account } = linkOwner(link)
  if (!issuer && !account) return 'QR code read. It doesn’t say whose code it is.'
  return `QR code read: ${issuer && account ? `${issuer} (${account})` : issuer || account}`
}
