import { Pill } from '@brxsys/ui-kit'
import type { Entry } from './api'

export function ScopePill({ entry }: { entry: Entry }) {
  if (!entry.shared) return <Pill tone="accent">Personal</Pill>
  return <Pill title={entry.overridden ? 'Your personal one is used' : undefined}>Shared</Pill>
}
