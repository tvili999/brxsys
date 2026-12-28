import { Button } from '@brxsys/ui-kit'
import { Flag, Lock } from '@brxsys/ui-kit/icons'
import type { TaskRef } from '../api'

/** Why an automation flagged the task. */
export function FlagNotice({ flag, onClear }: { flag: string; onClear: () => void }) {
  return (
    <div className="flagged" role="status">
      <Flag aria-hidden />
      <p>{flag}</p>
      <Button size="sm" variant="ghost" onClick={onClear}>
        Clear
      </Button>
    </div>
  )
}

/** The unfinished tasks it waits on; nothing when there are none. */
export function WaitingNotice({ dependencies, onOpen }: { dependencies: TaskRef[]; onOpen: (task: number) => void }) {
  const waiting = dependencies.filter((d) => !d.done)
  if (!waiting.length) return null
  return (
    <div className="waiting" role="status">
      <Lock aria-hidden />
      <p>
        {waiting.length === 1 ? (
          <>
            <strong>Waits on #{waiting[0].id}</strong> {waiting[0].title}, still in {waiting[0].column_name}.
          </>
        ) : (
          <>
            <strong>Waits on {waiting.length} tasks:</strong> {waiting.map((w) => `#${w.id}`).join(', ')}.
          </>
        )}{' '}
        It can start once {waiting.length === 1 ? 'that’s' : 'they’re'} done.
      </p>
      <Button size="sm" onClick={() => onOpen(waiting[0].id)}>
        Open #{waiting[0].id}
      </Button>
    </div>
  )
}
