import { Button, IconButton, Modal, Toggle } from '@brxsys/ui-kit'
import { ArrowDownToLine, ArrowRight, Check, GitMerge, Info, TriangleAlert, X } from '@brxsys/ui-kit/icons'
import { useState, useSyncExternalStore, type ReactNode } from 'react'
import type { Review } from './contract'
import type { Drafts } from './drafts'
import type { Step } from './merger'
import { countCommits, reasonOf, type Choice, type Choices, type Merging } from './merging'
import { Connect } from './SentNote'
import type { MergingView } from './useMerging'

type MergeDialogProps = { view: MergingView; review: Review; commits: number | null; drafts: Drafts; service: string }

export function MergeDialog({ view, review, commits, drafts, service }: MergeDialogProps) {
  const { merger, known, step, isAsking, hasNewer, close, showNewer } = view
  const [chosen, setChosen] = useState<Partial<Choices>>({})
  if (!known) return null

  const isWorking = step?.kind === 'merging' || step?.kind === 'looking'
  const isUnclear = step?.kind === 'unclear'
  const isStale = hasNewer && !isWorking && !isUnclear
  const reason = reasonOf(known, review.target_branch, service)
  const hasChoices = !isStale && !isUnclear && (isWorking || !reason)
  const valueOf = (name: keyof Choices) => (known[name].fixed ? known[name].on : (chosen[name] ?? known[name].on))
  const choose = (name: keyof Choices) => (on: boolean) => setChosen((now) => ({ ...now, [name]: on }))
  const leave = () => {
    if (isWorking) return
    setChosen({})
    close()
  }
  const merge = () => void merger.merge(review.version, { delete_branch: valueOf('delete_branch'), squash: valueOf('squash') })

  return (
    <Modal
      open={isAsking}
      onClose={leave}
      className="merge-dialog"
      title={
        <span className="merge-title">
          <span>
            Merge {review.number} into {review.target_branch}?
          </span>
          <IconButton variant="ghost" icon={<X />} label="Close" aria-disabled={isWorking} onClick={leave} />
        </span>
      }
      actions={
        <>
          <span className="merge-as">
            Merges in {service} as {known.me}
          </span>
          <Button variant="ghost" className="merge-cancel" aria-disabled={isWorking} onClick={leave}>
            Cancel
          </Button>
          {isStale && (
            <Button variant="primary" className="merge-go" icon={<ArrowDownToLine />} onClick={showNewer}>
              Show the new changes
            </Button>
          )}
          {isUnclear && (
            <Button variant="primary" className="merge-go" onClick={() => void merger.lookAgain(review.version)}>
              Look again
            </Button>
          )}
          {!isStale && !isUnclear && (
            <Button
              variant="primary"
              className="merge-go"
              icon={isWorking ? <span className="bx-spinner" aria-hidden /> : <GitMerge />}
              aria-disabled={isWorking || reason !== null}
              aria-busy={isWorking}
              onClick={() => !isWorking && !reason && merge()}
            >
              {goLabel(step)}
            </Button>
          )}
        </>
      }
    >
      <div className="merge-body">
        <p className="merge-branches">
          <code>{review.source_branch}</code>
          <ArrowRight aria-label="into" />
          <code>{review.target_branch}</code>
          {commits !== null && <span>{countCommits(commits)}</span>}
        </p>
        <div className="merge-says" role="status">
          <Outcome step={step} isStale={isStale} service={service} />
        </div>
        {!isStale && !isUnclear && !isWorking && reason && step?.kind !== 'refused' && <Line tone="peach">{reason.text}</Line>}
        {hasChoices && (
          <>
            <Checks known={known} target={review.target_branch} />
            <ChoiceRow label="Delete the branch afterwards" choice={known.delete_branch} on={valueOf('delete_branch')} isOff={isWorking} onChange={choose('delete_branch')} />
            <ChoiceRow label="Squash into one commit" choice={known.squash} on={valueOf('squash')} isOff={isWorking} onChange={choose('squash')} />
            <UnsentDrafts drafts={drafts} />
          </>
        )}
      </div>
    </Modal>
  )
}

function goLabel(step: Step | null) {
  if (step?.kind === 'merging') return 'Merging'
  if (step?.kind === 'looking') return 'Looking'
  return step?.kind === 'missing' || step?.kind === 'refused' ? 'Try again' : 'Merge'
}

function Outcome({ step, isStale, service }: { step: Step | null; isStale: boolean; service: string }) {
  if (step?.kind === 'looking') return <Line tone="neutral">{service} didn’t answer yet. Looking whether it was merged…</Line>
  if (step?.kind === 'unclear') {
    return (
      <Line tone="rose">
        It isn’t known whether it was merged. {step.said} <Connect page={step.connect} />
      </Line>
    )
  }
  if (isStale) return <Line tone="peach">There are newer changes than those you see. Nothing was merged.</Line>
  if (step?.kind === 'missing') return <Line tone="rose">{service} didn’t answer, and it isn’t merged.</Line>
  if (step?.kind === 'refused') {
    return (
      <Line tone="rose">
        It wasn’t merged. {step.said} <Connect page={step.connect} />
      </Line>
    )
  }
  return null
}

function Line({ tone, children }: { tone: 'rose' | 'peach' | 'neutral'; children: ReactNode }) {
  return (
    <div className={`merge-line merge-line--${tone}`}>
      {tone === 'neutral' ? <Info aria-hidden /> : <TriangleAlert aria-hidden />}
      <span>{children}</span>
    </div>
  )
}

const PIPELINES = { passed: 'The pipeline passed', running: 'The pipeline is still running', failed: 'The pipeline failed' } as const

function Checks({ known: { pipeline, behind }, target }: { known: Merging; target: string }) {
  const place = behind === null ? '' : behind === 0 ? `, and up to date with ${target}` : `, but ${countCommits(behind)} behind ${target}`
  return (
    <ul className="merge-checks">
      {pipeline && (
        <li>
          {pipeline.state === 'passed' ? <Check aria-hidden /> : <TriangleAlert className="merge-check--open" aria-hidden />}
          {PIPELINES[pipeline.state]}
        </li>
      )}
      <li>
        <Check aria-hidden />
        No conflicts{place}
      </li>
    </ul>
  )
}

type ChoiceRowProps = { label: string; choice: Choice; on: boolean; isOff: boolean; onChange: (on: boolean) => void }

function ChoiceRow({ label, choice, on, isOff, onChange }: ChoiceRowProps) {
  return (
    <label className="merge-choice">
      <span>
        {label}
        {choice.fixed && <span className="merge-choice-why">The project decides this</span>}
      </span>
      <Toggle checked={on} disabled={choice.fixed || isOff} onChange={(event) => onChange(event.target.checked)} />
    </label>
  )
}

function UnsentDrafts({ drafts }: { drafts: Drafts }) {
  const written = useSyncExternalStore(drafts.subscribe, drafts.list)
  const count = written.filter(({ body, was }) => body.trim() && body !== was).length
  if (count === 0) return null
  return (
    <p className="merge-drafts">
      {count === 1 ? 'A comment you wrote isn’t sent yet. It stays here as a draft.' : `${count} comments you wrote aren’t sent yet. They stay here as drafts.`}
    </p>
  )
}
