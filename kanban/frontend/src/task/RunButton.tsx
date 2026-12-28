import { Button, Modal } from '@brxsys/ui-kit'
import { RotateCcw, Square } from '@brxsys/ui-kit/icons'
import type { Run, TaskDetail } from '../api'
import { useRunAgain } from './useRunAgain'

type Props = {
  task: TaskDetail
  /** Newest first. */
  runs: Run[]
  /** Whether the task's column has a pipeline. */
  runnable: boolean
  onRun: () => Promise<boolean>
  onStop: (run: number) => void
  /** The run was started or refused. */
  onAnswer: (started: boolean) => void
}

/** Stops the run that's going on; without one, runs the automation of the task's column again. */
export function RunButton({ task, runs, runnable, onRun, onStop, onAnswer }: Props) {
  const { asking, ask, cancel, starting, start } = useRunAgain({ column: task.column_id, run: onRun, onAnswer })
  const running = runs.find((run) => run.status === 'running')
  // A task that a package moved here may not have run yet.
  const again = runs.some((run) => run.column_id === task.column_id) ? ' again' : ''
  return (
    <>
      {/* Keyed, so that a key held down on the one doesn't go on to the other. */}
      {running ? (
        <Button key="stop" size="sm" variant="ghost" className="task-tabs-action" icon={<Square />} onClick={() => onStop(running.id)}>
          Stop run
        </Button>
      ) : (
        runnable && (
          <Button key="run" size="sm" variant="ghost" className="task-tabs-action" icon={<RotateCcw />} disabled={starting} onClick={ask}>
            Run{again}
          </Button>
        )
      )}
      <Modal
        open={asking}
        onClose={cancel}
        icon={<RotateCcw />}
        title={`Run the automation of ${task.column_name}${again}?`}
        description={again ? 'Its steps start from the beginning, and can do things a second time, such as deploying.' : 'It starts as if the task had just entered the column.'}
        actions={
          <>
            <Button variant="ghost" onClick={cancel}>
              Cancel
            </Button>
            <Button variant="primary" onClick={() => void start()}>
              Run{again}
            </Button>
          </>
        }
      />
    </>
  )
}
