import { cx } from '@brxsys/ui-kit'
import { ArrowRight, Flag, LockKeyhole, RotateCcw, X, Zap } from '@brxsys/ui-kit/icons'
import {
  Background,
  ConnectionMode,
  Controls,
  Handle,
  MarkerType,
  Position,
  ReactFlow,
  useReactFlow,
  useStore,
  type Edge as FlowEdge,
  type Node as FlowNode,
  type NodeProps,
} from '@xyflow/react'
import '@xyflow/react/dist/style.css'
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type FocusEvent } from 'react'
import type { Run, RunPipeline as Pipeline, RunPipelineNode, RunStep } from '../api'
import { isStep, PORT_COLORS, portTone } from '../pipeline'
import { inReadingOrder, layoutFor, longView, PADDING, sidesOf, type Box, type Layout } from './pipelineLayout'
import { attemptsOf, linkId, moveFailed, pathOf, spokenStep, stateLabel } from './pipelineRun'
import { STEP_LOOKS } from './stepLooks'
import { formatTime } from './times'
import { useNow } from './useNow'

type StepData = { name: string; attempts: RunStep[]; selected: boolean; onPick: (step: RunStep) => void }
type MarkData = { kind: RunPipelineNode['kind']; caption: string; label: string; tone: string | null; failed?: boolean }
type StepNode = FlowNode<StepData, 'step'>
type MarkNode = FlowNode<MarkData, 'mark'>

const SIDES = { left: Position.Left, right: Position.Right, top: Position.Top, bottom: Position.Bottom }

/** Where links can meet a node: the middle of each side. */
const Handles = () =>
  Object.entries(SIDES).map(([side, position]) => <Handle key={side} type="source" id={side} position={position} isConnectable={false} />)

function StepView({ id, data: { name, attempts, selected, onPick } }: NodeProps<StepNode>) {
  const flow = useReactFlow()
  const step = attempts.at(-1) ?? null
  const now = useNow(step?.status === 'running')
  const look = step && STEP_LOOKS[step.status]

  // One reached with the keyboard may be out of view, where the browser can't scroll to it.
  const onFocus = (event: FocusEvent<HTMLButtonElement>) => {
    const button = event.currentTarget
    const view = button.closest('.react-flow')?.getBoundingClientRect()
    if (!view || !button.matches(':focus-visible')) return
    const box = button.getBoundingClientRect()
    if (box.left >= view.left && box.right <= view.right && box.top >= view.top && box.bottom <= view.bottom) return
    const node = flow.getNode(id)!
    void flow.setCenter(node.position.x + node.width! / 2, node.position.y + node.height! / 2, { zoom: flow.getZoom() })
  }

  return (
    <>
      <button
        type="button"
        className={cx('run-node', look ? `bx-tone-${look.tone}` : 'run-node--unstarted')}
        aria-label={spokenStep(name, attempts)}
        aria-pressed={selected}
        // Nothing to show, but it can still be reached and read.
        aria-disabled={!step}
        title={name}
        onFocus={onFocus}
        onClick={() => step && onPick(step)}
      >
        <span className="run-node-name">{name}</span>
        <span className="run-node-state">
          {look && <look.Icon className={cx(step?.status === 'running' && 'run-card-spin')} aria-hidden />}
          <span>{stateLabel(step, now)}</span>
        </span>
        {attempts.length > 1 && (
          <span className="run-node-attempts">
            <RotateCcw aria-hidden />
            {attempts.length}
          </span>
        )}
      </button>
      <Handles />
    </>
  )
}

const MARKS = { start: Zap, move: ArrowRight, fail: Flag }

/** The start, an end, or a join. */
function MarkView({ data: { kind, caption, label, tone, failed } }: NodeProps<MarkNode>) {
  const Icon = failed ? X : kind === 'start' || kind === 'move' || kind === 'fail' ? MARKS[kind] : null
  return (
    <>
      <div className={cx(Icon ? 'run-mark' : 'run-join', tone && `run-mark--on bx-tone-${tone}`)} role="img" aria-label={label} title={label}>
        {Icon ? <Icon aria-hidden /> : caption}
      </div>
      {Icon && (
        <span className="run-mark-caption" aria-hidden>
          {caption}
        </span>
      )}
      <Handles />
    </>
  )
}

const nodeTypes = { step: StepView, mark: MarkView }

function markOf(node: RunPipelineNode, run: Run, reached: boolean): MarkData {
  const { kind } = node
  switch (kind) {
    case 'start': {
      const time = formatTime(run.started_at)
      return { kind, caption: time, label: `Started at ${time}`, tone: 'accent' }
    }
    case 'join': {
      const any = node.config.mode === 'any'
      return { kind, caption: any ? 'any' : 'all', label: `Join: goes on after ${any ? 'any link' : 'all links'}`, tone: reached ? 'blue' : null }
    }
    case 'move': {
      const column = node.target_column_name ?? (node.target_column_id === null ? 'No column' : 'A deleted column')
      const failed = reached && moveFailed(run)
      const tone = failed || node.config.outcome === 'failure' ? 'rose' : 'green'
      const verb = failed ? 'Couldn’t move' : reached ? 'Moved' : 'Moves'
      return { kind, caption: column, label: `${verb} the task to: ${column}`, tone: reached ? tone : null, failed }
    }
    default: {
      const caption = node.name || 'Flag the task'
      return { kind, caption, label: `${caption}${reached ? ' (flagged)' : ''}`, tone: reached ? 'rose' : null }
    }
  }
}

type View = { run: Run; pipeline: Pipeline; layout: Layout; shown: RunStep | null; onPick: (step: RunStep) => void }

function toFlow({ run, pipeline, layout: { boxes, turned }, shown, onPick }: View) {
  const { links, reached } = pathOf(run, pipeline)
  const nodes = inReadingOrder(pipeline.nodes, boxes, turned).map((node): StepNode | MarkNode => {
    const { x, y, width, height } = boxes.get(node.id)!
    // The size is said rather than measured: a node without it is measured anew at every change.
    const place = { id: String(node.id), position: { x, y }, width, height, measured: { width, height } }
    if (!isStep(node.kind)) return { ...place, type: 'mark', data: markOf(node, run, reached.has(node.id)) }
    const attempts = attemptsOf(run, node.id)
    return {
      ...place,
      type: 'step',
      data: { name: node.name || node.config.script || 'Step', attempts, selected: shown?.node_id === node.id, onPick },
    }
  })
  const edges = pipeline.edges.flatMap((edge): FlowEdge[] => {
    const [from, to] = [boxes.get(edge.from), boxes.get(edge.to)]
    if (!from || !to) return []
    const sides = sidesOf(from, to, turned)
    const taken = links.has(linkId(edge))
    const color = PORT_COLORS[taken ? portTone(edge.port) : 'neutral']
    return [
      {
        id: linkId(edge),
        source: String(edge.from),
        sourceHandle: sides.from,
        target: String(edge.to),
        targetHandle: sides.to,
        type: sides.back ? 'smoothstep' : 'default',
        pathOptions: sides.back ? { borderRadius: 14 } : undefined,
        className: taken ? 'run-link--taken' : 'run-link',
        style: { stroke: color },
        markerEnd: { type: MarkerType.ArrowClosed, color, width: 13, height: 13 },
        // Over the others, where they cross.
        zIndex: taken ? 1 : 0,
      } as FlowEdge,
    ]
  })
  return { nodes, edges }
}

const FIT = { maxZoom: 1, padding: { x: `${PADDING.x}px`, top: `${PADDING.top}px`, bottom: `${PADDING.bottom}px` } } as const

type RefitProps = { moved: { current: boolean }; layout: Layout; focus: { current: Box | undefined } }

/** Fits the pipeline at first, and again when its box changes, e.g. as a phone is turned, unless it
 * was moved. One whose nodes got other places is always fitted. One too long to be read whole shows
 * the part around `focus`. */
function Refit({ moved, layout, focus }: RefitProps) {
  const { turned } = layout
  const flow = useReactFlow()
  const width = useStore((state) => state.width)
  const height = useStore((state) => state.height)
  const last = useRef(turned)
  useEffect(() => {
    if (last.current !== turned) moved.current = false
    last.current = turned
    if (!width || !height || moved.current) return
    const long = longView(layout, { width, height }, focus.current)
    void (long ? flow.setViewport(long) : flow.fitView(FIT))
  }, [flow, width, height, moved, turned, layout, focus])
  return null
}

type Props = {
  run: Run
  pipeline: Pipeline
  shown: RunStep | null
  /** A step was picked: its latest attempt. */
  onPick: (step: RunStep) => void
}

/**
 * A run's pipeline as it ran, to look at: how each step is, which links were taken, and a click on a
 * step shows it. Give it the run as the `key`, so that each starts fitted to the box; within a run
 * the view stays where it is. Dragging pans it, and two fingers or Ctrl and the wheel zoom it: one
 * finger and the wheel are left to the page.
 */
export function RunPipeline({ run, pipeline, shown, onPick }: Props) {
  const box = useRef<HTMLDivElement>(null)
  const moved = useRef(false)
  const pick = useRef(onPick)
  pick.current = onPick
  const [width, setWidth] = useState(Infinity)
  useLayoutEffect(() => {
    const element = box.current!
    const measure = () => setWidth(element.clientWidth)
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(element)
    return () => observer.disconnect()
  }, [])
  const layout = useMemo(() => layoutFor(pipeline.nodes, width), [pipeline, width])
  const { nodes, edges } = useMemo(
    () => toFlow({ run, pipeline, layout, shown, onPick: (step) => pick.current(step) }),
    [run, pipeline, layout, shown],
  )
  const focus = useRef<Box>(undefined)
  focus.current = shown ? layout.boxes.get(shown.node_id) : undefined
  // As high as the pipeline is once it's fitted to the width.
  const { width: wide, height: high } = layout.extent

  // React Flow takes any touch for itself. Those of one finger don't get to it.
  useEffect(() => {
    const element = box.current!
    const onTouch = (event: TouchEvent) => event.touches.length === 1 && event.stopPropagation()
    element.addEventListener('touchstart', onTouch, { capture: true, passive: true })
    return () => element.removeEventListener('touchstart', onTouch, { capture: true })
  }, [])

  const onMoved = () => {
    moved.current = true
  }
  return (
    <section className={cx('run-pipeline', layout.turned && 'run-pipeline--turned')} aria-label="Pipeline">
      <header>
        <span className="run-pipeline-note">
          <LockKeyhole aria-hidden /> Read-only
        </span>
        <span>Pick a step to see its session</span>
      </header>
      <div ref={box} className="run-pipeline-box" style={{ aspectRatio: `${wide} / ${high}`, maxHeight: `min(${high}px, 75dvh)` }}>
        <ReactFlow
          nodes={nodes}
          edges={edges}
          nodeTypes={nodeTypes}
          connectionMode={ConnectionMode.Loose}
          nodesDraggable={false}
          nodesConnectable={false}
          nodesFocusable={false}
          edgesFocusable={false}
          elementsSelectable={false}
          deleteKeyCode={null}
          selectionKeyCode={null}
          multiSelectionKeyCode={null}
          zoomOnScroll={false}
          zoomOnDoubleClick={false}
          preventScrolling={false}
          // Null when it's moved from here, not by the user.
          onMoveStart={(event) => event && onMoved()}
          minZoom={0.2}
          maxZoom={1.6}
        >
          <Background gap={20} size={1.2} />
          <Controls orientation="horizontal" showInteractive={false} fitViewOptions={FIT} onZoomIn={onMoved} onZoomOut={onMoved} onFitView={() => (moved.current = false)} />
          <Refit moved={moved} layout={layout} focus={focus} />
        </ReactFlow>
      </div>
    </section>
  )
}
