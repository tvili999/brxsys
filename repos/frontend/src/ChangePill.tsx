import { Pill } from '@brxsys/ui-kit'
import type { Change } from './contract'

const CHANGES = {
  added: { label: 'new', tone: 'green' },
  deleted: { label: 'deleted', tone: 'rose' },
  renamed: { label: 'renamed', tone: 'blue' },
} as const

/** What happened to the file, unless its lines just changed. */
export function ChangePill({ change }: { change: Change }) {
  if (change === 'changed') return null
  const { label, tone } = CHANGES[change]
  return (
    <Pill tone={tone} className="small-pill change-pill">
      {label}
    </Pill>
  )
}
