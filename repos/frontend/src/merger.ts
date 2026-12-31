import { ask, type Answered, type At, type Failed } from './discussions'
import { readMerging, type Choices, type Merging } from './merging'
import { clock, LOOK_AFTER_MS, type Clock } from './talk'

export type Trouble = { said: string; connect: string | null }

export type Step =
  | { kind: 'merging' }
  | { kind: 'looking' }
  | { kind: 'missing' }
  | ({ kind: 'unclear' } & Trouble)
  | ({ kind: 'refused' } & Trouble)
  | { kind: 'outdated' }
  | { kind: 'rebasing' }
  | ({ kind: 'rebase-failed' } & Trouble)

export type MergerState = { known: Merging | null; problem: Failed | null; step: Step | null }

const FOLLOW_REBASE_MS = 2000
const FAILURES_UNTIL_UNKNOWN = 5

export const isBusy = (step: Step | null) => step?.kind === 'merging' || step?.kind === 'looking' || step?.kind === 'rebasing'

export class Merger {
  private state: MergerState = { known: null, problem: null, step: null }
  private readonly listeners = new Set<() => void>()
  private asked = 0
  private answered = 0
  private changes = 0
  private stopped = false
  private readonly at: At
  private readonly clock: Clock

  constructor(at: At, time: Clock = clock) {
    this.at = at
    this.clock = time
  }

  readonly subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => void this.listeners.delete(listener)
  }

  readonly snapshot = () => this.state

  start() {
    this.stopped = false
    this.forget()
    void this.refresh()
  }

  stop() {
    this.stopped = true
  }

  forget() {
    const { step } = this.state
    if (step && !isBusy(step) && step.kind !== 'unclear') this.show({ step: null })
  }

  async refresh(): Promise<boolean> {
    const mine = ++this.asked
    const changes = this.changes
    const answer = await ask(this.at, 'merging', readMerging)
    if (changes !== this.changes) return this.refresh()
    if (!answer.ok) {
      if (mine > this.answered) this.show({ problem: answer })
      return false
    }
    if (mine > this.answered) {
      this.answered = mine
      this.take(answer.value)
    }
    return true
  }

  async merge(version: string, choices: Choices) {
    if (isBusy(this.state.step)) return
    this.show({ step: { kind: 'merging' } })
    const answer = await this.change('merge', { version, ...choices })
    if (this.isMerged()) return this.show({ step: null })
    if (answer.ok || answer.unsure) return this.look(version, LOOK_AFTER_MS)
    await this.refresh()
    if (this.isMerged()) return this.show({ step: null })
    this.show({ step: answer.outdated ? { kind: 'outdated' } : { kind: 'refused', said: answer.said, connect: answer.connect } })
  }

  async lookAgain(version: string) {
    if (!isBusy(this.state.step)) await this.look(version, [0])
  }

  async rebase(version: string, showNew: () => void) {
    if (isBusy(this.state.step)) return
    const failedBefore = this.state.known?.failed ?? null
    this.show({ step: { kind: 'rebasing' } })
    const answer = await this.change('rebase', { version })
    if (!answer.ok && !answer.unsure) {
      await this.refresh()
      return this.rebaseFailed(answer)
    }
    const hasBegun = () => {
      const { known } = this.state
      return known?.blocked?.why === 'rebasing' || known?.version !== version || (known.failed !== null && known.failed !== failedBefore)
    }
    if (!answer.ok && !(await this.lookUntil(hasBegun))) {
      if (this.stopped) return this.show({ step: null })
      const said = this.state.problem ? `It isn’t known whether the rebase began. ${this.state.problem.said}` : `${answer.said} The rebase didn’t begin.`
      return this.rebaseFailed({ said, connect: answer.connect })
    }
    if (!(await this.followRebase())) return
    const { known } = this.state
    if (known && known.version !== version && !this.isMerged()) showNew()
    else if (known?.failed) return this.rebaseFailed({ said: known.failed, connect: null })
    this.show({ step: null })
  }

  private async followRebase(): Promise<boolean> {
    let failures = 0
    while (failures > 0 || this.state.known?.blocked?.why === 'rebasing') {
      await this.clock.wait(FOLLOW_REBASE_MS)
      await this.clock.seen()
      if (this.stopped) {
        this.show({ step: null })
        return false
      }
      failures = (await this.refresh()) ? 0 : failures + 1
      if (failures < FAILURES_UNTIL_UNKNOWN) continue
      const { said = '', connect = null } = this.state.problem ?? {}
      this.rebaseFailed({ said: `It isn’t known how the rebase went. ${said}`, connect })
      return false
    }
    return true
  }

  private rebaseFailed({ said, connect }: Trouble) {
    this.show({ step: { kind: 'rebase-failed', said, connect } })
  }

  private async change(what: 'merge' | 'rebase', body: object): Promise<Answered<Merging>> {
    const answer = await ask(this.at, what, readMerging, { method: 'PUT', body })
    this.changes++
    if (answer.ok) this.take(answer.value)
    return answer
  }

  private async look(version: string, after: number[]) {
    this.show({ step: { kind: 'looking' } })
    const isFound = await this.lookUntil(() => this.isMerged(), after)
    if (isFound || this.stopped) return this.show({ step: null })
    const { problem, known } = this.state
    if (problem) return this.show({ step: { kind: 'unclear', said: problem.said, connect: problem.connect } })
    this.show({ step: known?.version === version ? { kind: 'missing' } : { kind: 'outdated' } })
  }

  private async lookUntil(isThere: () => boolean, after: number[] = LOOK_AFTER_MS): Promise<boolean> {
    for (const ms of after) {
      if (ms) await this.clock.wait(ms)
      await this.clock.seen()
      if (this.stopped) return false
      if ((await this.refresh()) && isThere()) return true
    }
    return false
  }

  private isMerged() {
    return this.state.known?.state === 'merged'
  }

  private take(known: Merging) {
    const { step } = this.state
    const isSettled = known.state === 'merged' && !isBusy(step)
    const isClear = step?.kind === 'unclear'
    this.show({ known, problem: null, step: isSettled ? null : isClear ? { kind: 'missing' } : step })
  }

  private show(more: Partial<MergerState>) {
    this.state = { ...this.state, ...more }
    this.listeners.forEach((listener) => listener())
  }
}
