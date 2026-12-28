import { useEffect, useState } from 'react'
import { api, type Pipeline, type TaskDetail } from '../api'

/** The pipeline of the task's column; null when it has none that runs. `version` is bumped when the
 * board's pipelines may have changed. */
export function useColumnPipeline({ board_id: board, column_id: column }: TaskDetail, version: number): Pipeline | null {
  const [pipelines, setPipelines] = useState<Pipeline[]>([])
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

  const pipeline = pipelines.find((of) => of.column_id === column)
  // One whose start leads nowhere never runs.
  const runs = pipeline?.nodes.some((node) => node.kind === 'start' && pipeline.edges.some((edge) => edge.from === node.id))
  return pipeline && runs ? pipeline : null
}
