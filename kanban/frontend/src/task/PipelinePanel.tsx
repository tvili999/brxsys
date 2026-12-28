import { Button } from '@brxsys/ui-kit'
import { Settings } from '@brxsys/ui-kit/icons'
import type { Pipeline, TaskDetail } from '../api'
import { isStep } from '../pipeline'
import { Panel } from './parts'

type Props = {
  task: TaskDetail
  /** The one of the task's column, if it has one. */
  pipeline: Pipeline | null
  onEdit: () => void
}

/** What the task's column runs. Nothing for a column without a pipeline. */
export function PipelinePanel({ task, pipeline, onEdit }: Props) {
  if (!pipeline) return null
  const steps = pipeline.nodes.filter((node) => isStep(node.kind)).length
  return (
    <Panel title="Pipeline" className="rail-panel--pipeline">
      <p className="muted">
        {task.column_name} runs {steps} {steps === 1 ? 'step' : 'steps'} when a task enters it.
      </p>
      <Button size="sm" variant="soft" icon={<Settings />} onClick={onEdit}>
        Edit in board settings
      </Button>
    </Panel>
  )
}
