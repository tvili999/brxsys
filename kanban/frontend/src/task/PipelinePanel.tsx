import { Button } from '@brxsys/ui-kit'
import { Settings } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'
import { api, type Pipeline, type TaskDetail } from '../api'
import { isStep } from '../pipeline'
import { Panel } from './parts'

type Props = {
  task: TaskDetail
  /** Bumped when the board's pipelines may have changed. */
  version: number
  onEdit: () => void
}

/** What the task's column runs. Nothing for a column without a pipeline. */
export function PipelinePanel({ task, version, onEdit }: Props) {
  const [pipelines, setPipelines] = useState<Pipeline[]>([])
  const board = task.board_id
  useEffect(() => {
    let live = true
    api.pipelines(board).then(
      (all) => live && setPipelines(all),
      // The page says so already when the board can't be reached, and it's asked again after that.
      () => {},
    )
    return () => {
      live = false
    }
  }, [board, version])

  const pipeline = pipelines.find((of) => of.column_id === task.column_id)
  // One whose start leads nowhere never runs.
  if (!pipeline?.nodes.some((node) => node.kind === 'start' && pipeline.edges.some((edge) => edge.from === node.id))) return null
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
