import type { Run, RunPipeline, RunPipelineNode, RunStep, PipelineEdge, StepStatus } from '../api'
import { isStep } from '../pipeline'
import { formatDuration } from './times'

/** Every time a node's step ran in the run, the first one first. */
export const attemptsOf = (run: Run, node: number): RunStep[] => run.steps.filter((step) => step.node_id === node)

/** How a step of the pipeline is: as its latest attempt, or not started. */
export type NodeState = StepStatus | 'unstarted'

/** A state in a word or three, and how long the step took or has been at it. */
export function stateLabel(step: RunStep | null, now = new Date().toISOString()): string {
  if (!step) return 'Not started'
  const took = (until: string | null) => (step.started_at && until ? ` · ${formatDuration(step.started_at, until)}` : '')
  switch (step.status) {
    case 'queued':
      return 'Queued'
    case 'running':
      return `Working${took(now)}`
    case 'waiting':
      return 'Needs answer'
    case 'succeeded':
      return `Done${took(step.ended_at)}`
    case 'failed':
      return 'Failed'
    case 'stopped':
      return 'Stopped'
  }
}

/** A step's name for screen readers. It doesn't count the time of one that's working, which would
 * be read out again and again. */
export function spokenStep(name: string, attempts: RunStep[]): string {
  const step = attempts.at(-1) ?? null
  const state = step?.status === 'waiting' ? 'waits for an answer' : step?.status === 'running' ? 'working' : stateLabel(step).toLowerCase()
  return [name, state.replace(' · ', ' in '), attempts.length > 1 && `${attempts.length} attempts`].filter(Boolean).join(', ')
}

export const linkId = ({ from, port, to }: PipelineEdge) => `${from}:${port}>${to}`

/** The nodes reachable from the start without going through `without`. */
function reachableWithout({ nodes, edges }: RunPipeline, without: number): Set<number> {
  const seen = new Set<number>()
  const visit = (node: number) => {
    if (node === without || seen.has(node)) return
    seen.add(node)
    for (const edge of edges) if (edge.from === node) visit(edge.to)
  }
  for (const node of nodes) if (node.kind === 'start') visit(node.id)
  return seen
}

/** The output a step went on along, if it ended by itself. An agent that couldn't be started has no
 * session: the run ended there. A script that couldn't goes on along its failure. */
function wentOn(step: RunStep): 'success' | 'failure' | null {
  if (step.status === 'succeeded') return 'success'
  return step.status === 'failed' && (step.kind === 'script' || step.session_id !== null) ? 'failure' : null
}

/** Whether the move a run ended at couldn't be made, as its column was gone. Only the run's reason
 * tells (see `automations.rs`): one that moved the task can be a failed run too. */
export const moveFailed = (run: Run) => run.status === 'failed' && run.reason === 'a move had no column to move to'

/**
 * The links a run took, and the ends and joins it went on to. A run keeps only its steps, so this
 * goes through them in the order they ended, following the links as the backend's automations do
 * (see `automations.rs`, also for how joins count what arrives).
 */
export function pathOf(run: Run, pipeline: RunPipeline): { links: Set<string>; reached: Set<number> } {
  const nodes = new Map(pipeline.nodes.map((node) => [node.id, node]))
  const links = new Set<string>()
  const reached = new Set<number>()
  const arrivals = new Map<number, number>()
  const joins = new Map<number, { first: Set<string>; arrived: Set<string>; fired: boolean }>()
  let ended = false

  const joinGoesOn = (join: RunPipelineNode, link: string) => {
    let at = joins.get(join.id)
    if (!at) {
      const before = reachableWithout(pipeline, join.id)
      const first = pipeline.edges.filter((edge) => edge.to === join.id && before.has(edge.from))
      joins.set(join.id, (at = { first: new Set(first.map(linkId)), arrived: new Set(), fired: false }))
    }
    // One that comes round a loop through the join itself.
    if (!at.first.has(link)) return true
    at.arrived.add(link)
    const allIn = at.arrived.size === at.first.size
    const goesOn = join.config.mode === 'any' ? !at.fired : allIn
    at.fired = !allIn
    if (allIn) at.arrived.clear()
    return goesOn
  }

  const goOn = (from: number, port: string) => {
    for (const edge of pipeline.edges) {
      if (ended) return
      const node = edge.from === from && edge.port === port ? nodes.get(edge.to) : undefined
      if (!node) continue
      const link = linkId(edge)
      if (isStep(node.kind)) {
        const ran = attemptsOf(run, node.id).length
        const arrived = (arrivals.get(node.id) ?? 0) + 1
        arrivals.set(node.id, arrived)
        if (ran > 0) links.add(link)
        // It arrived without the step running again: past its rounds, which ended the run.
        if (arrived > ran && run.status !== 'running') ended = true
        continue
      }
      links.add(link)
      if (node.kind === 'join') {
        if (!joinGoesOn(node, link)) continue
        reached.add(node.id)
        goOn(node.id, 'next')
      } else {
        reached.add(node.id)
        ended = true
      }
    }
  }

  const start = pipeline.nodes.find((node) => node.kind === 'start')
  if (start) goOn(start.id, 'next')
  const over = run.steps.filter((step) => step.ended_at && wentOn(step))
  over.sort((a, b) => Date.parse(a.ended_at!) - Date.parse(b.ended_at!) || a.id - b.id)
  for (const step of over) goOn(step.node_id, wentOn(step)!)
  return { links, reached }
}
