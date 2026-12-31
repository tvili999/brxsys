import { NO_SEARCH, searchIn, stepThrough, type Search } from './graphSearch'
import { branchNamed, pathOfHistory, pathOfRefs, readHistoryPage, readRefs, sameRefs, type Refs } from './history'
import { History, type Row } from './lanes'
import { askFor, type Answer, type Known, type System, type Trouble } from './open'
import type { ProjectCommits } from './projectCommits'
import { EVERY_OPEN_ONE, pathOfPage, readReviewPage, type ListedReview } from './reviews'

export type GraphState = {
  branch: string | null
  refs: Refs | null
  rows: Row[] | null
  next: string | null
  step: 'loading' | 'adding' | 'refreshing' | null
  trouble: Trouble | null
  addingTrouble: Trouble | null
  reviews: ReadonlyMap<string, ListedReview>
  opened: string | null
  search: Search
}

type Read = { history: History; next: string | null; pages: number }

const READS_OF_A_CHANGING_LIST = 3
const PAGES_TO_FIND_THE_LAST_ONE_AGAIN = 2
const PAGES_OF_REVIEWS = 10

const NOTHING_LOADED = { refs: null, rows: null, next: null, opened: null }

export class Graph {
  scrolledTo = 0
  gap = 0
  private state: GraphState = { ...NOTHING_LOADED, branch: null, step: null, trouble: null, addingTrouble: null, reviews: new Map(), search: NO_SEARCH }
  private readonly listeners = new Set<() => void>()
  private asking = new AbortController()
  private visit = new AbortController()
  private history = new History([], { main: null, tips: [] })
  private pages = 1
  private looksForMissing = true
  private readonly system: System
  private readonly provider: Known
  private readonly project: string
  private readonly commits: ProjectCommits

  constructor(system: System, provider: Known, project: string, commits: ProjectCommits) {
    this.system = system
    this.provider = provider
    this.project = project
    this.commits = commits
  }

  readonly subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => void this.listeners.delete(listener)
  }

  readonly snapshot = () => this.state

  open(branch: string | null): () => void {
    this.visit = new AbortController()
    if (branch === this.state.branch && this.state.rows) void this.refresh()
    else void this.load(branch)
    return () => {
      this.visit.abort()
      this.asking.abort()
      this.show({ step: null })
    }
  }

  pick(branch: string | null) {
    if (branch !== this.state.branch) void this.load(branch)
  }

  retry() {
    this.show({ trouble: null })
    return this.load(this.state.branch)
  }

  dropForConnecting() {
    this.show(NOTHING_LOADED)
  }

  readonly rememberGap = (px: number) => {
    this.gap = px
  }

  readonly toggle = (id: string) => {
    if (this.state.opened === id) return this.close()
    const row = this.state.rows?.find(({ commit }) => commit.id === id)
    if (!row) return
    this.commits.know(row.commit)
    void this.commits.openFiles(id)
    this.show({ opened: id })
  }

  readonly close = () => this.show({ opened: null })

  searchFor(text: string) {
    this.show({ search: searchIn(this.state.rows ?? [], text, null) })
  }

  stepToMatch(by: 1 | -1) {
    this.show({ search: stepThrough(this.state.search, by) })
  }

  async addMore() {
    const { step, next, rows, refs } = this.state
    if (next === null || !rows || !refs || step === 'loading' || step === 'adding') return
    const signal = this.start({ step: 'adding', addingTrouble: null })
    const answer = await this.askPage(refs, next, signal)
    if (signal.aborted) return
    if (!answer.ok) {
      if (answer.trouble.kind === 'outdated') return this.readAgain(signal, this.pages + 1)
      return this.show({ step: null, addingTrouble: answer.trouble })
    }
    this.history.add(answer.value.commits)
    if (answer.value.next === null && !this.history.isWhole && this.looksForMissing) {
      this.looksForMissing = false
      return this.readAgain(signal, this.pages + 1)
    }
    this.take(refs, { history: this.history, next: answer.value.next, pages: this.pages + 1 })
  }

  async refresh() {
    const { step, rows, trouble, branch, refs } = this.state
    if (step !== null) return
    if (!rows) return trouble?.kind === 'connect' ? undefined : this.load(branch)
    const signal = this.start({ step: 'refreshing' })
    void this.findReviews()
    const answer = await this.askRefs(signal)
    if (signal.aborted) return
    if (!answer.ok) return this.show({ step: null, trouble: answer.trouble })
    if (refs && sameRefs(refs, answer.value)) return this.show({ step: null, trouble: null })
    this.looksForMissing = true
    await this.readWith(answer.value, signal, this.pages)
  }

  private async load(branch: string | null) {
    const signal = this.start({ branch, step: 'loading' })
    this.looksForMissing = true
    void this.findReviews()
    const answer = await this.askRefs(signal)
    if (signal.aborted) return
    if (!answer.ok) return this.show({ ...NOTHING_LOADED, step: null, trouble: answer.trouble })
    this.show({ opened: null })
    await this.readWith(answer.value, signal, 1)
  }

  private async readAgain(signal: AbortSignal, pages: number) {
    const answer = await this.askRefs(signal)
    if (signal.aborted) return
    if (!answer.ok) return this.show({ step: null, addingTrouble: answer.trouble })
    await this.readWith(answer.value, signal, pages)
  }

  private async readWith(refs: Refs, signal: AbortSignal, pages: number) {
    const { step, rows } = this.state
    const last = step === 'loading' ? undefined : rows?.at(-1)?.commit.id
    let answer = await this.readPages(refs, signal, pages, last)
    for (let reads = 1; reads < READS_OF_A_CHANGING_LIST && !answer.ok && answer.trouble.kind === 'outdated'; reads++) {
      answer = await this.readPages(refs, signal, pages, last)
    }
    if (signal.aborted) return
    if (answer.ok) return this.take(refs, answer.value)
    if (step === 'loading') return this.show({ ...NOTHING_LOADED, step: null, trouble: answer.trouble })
    this.show({ step: null, [step === 'adding' ? 'addingTrouble' : 'trouble']: answer.trouble })
  }

  private async readPages(refs: Refs, signal: AbortSignal, wanted: number, last: string | undefined): Promise<Answer<Read>> {
    const { branch } = this.state
    const main = branchNamed(refs, branch ?? refs.defaultBranch ?? '')
    const history = new History(refs.all, { main: main?.commit ?? null, tips: branch === null ? refs.all : main ? [main] : [] })
    const isEnough = () => pages >= wanted && (last === undefined || history.has(last) || pages >= wanted + PAGES_TO_FIND_THE_LAST_ONE_AGAIN)
    let next: string | null = null
    let pages = 0
    while (!history.isWhole && !isEnough()) {
      const answer: Awaited<ReturnType<Graph['askPage']>> = await this.askPage(refs, next, signal)
      if (!answer.ok) return answer
      history.add(answer.value.commits)
      next = answer.value.next
      pages++
      if (next === null) break
    }
    return { ok: true, value: { history, next, pages: Math.max(1, pages) } }
  }

  private take(refs: Refs, { history, next, pages }: Read) {
    const { opened, search } = this.state
    const rows = [...history.rows]
    this.history = history
    this.pages = pages
    this.show({
      refs,
      rows,
      next: history.isWhole ? null : next,
      step: null,
      trouble: null,
      addingTrouble: null,
      opened: opened !== null && history.has(opened) ? opened : null,
      search: searchIn(rows, search.text, search.current),
    })
  }

  private async findReviews() {
    if (!this.provider.reviews) return
    const { signal } = this.visit
    const byBranch = new Map<string, ListedReview>()
    let next: string | null = null
    for (let page = 0; page < PAGES_OF_REVIEWS; page++) {
      const answer: Answer<{ reviews: ListedReview[]; next: string | null }> = await askFor(
        this.system,
        this.provider,
        pathOfPage(this.project, EVERY_OPEN_ONE, next),
        readReviewPage,
        signal,
      )
      if (signal.aborted || !answer.ok) return
      for (const review of answer.value.reviews) {
        if (!review.isFromFork && !byBranch.has(review.source_branch)) byBranch.set(review.source_branch, review)
      }
      next = answer.value.next
      if (next === null) break
    }
    this.show({ reviews: byBranch })
  }

  private askRefs(signal: AbortSignal) {
    return askFor(this.system, this.provider, pathOfRefs(this.project), readRefs, signal)
  }

  private askPage(refs: Refs, page: string | null, signal: AbortSignal) {
    const { branch } = this.state
    const from = branch === null ? null : (branchNamed(refs, branch)?.commit ?? null)
    return askFor(this.system, this.provider, pathOfHistory(this.project, from, page), readHistoryPage, signal)
  }

  private start(more: Partial<GraphState>): AbortSignal {
    this.asking.abort()
    this.asking = new AbortController()
    this.show(more)
    return this.asking.signal
  }

  private show(more: Partial<GraphState>) {
    this.state = { ...this.state, ...more }
    this.listeners.forEach((listener) => listener())
  }
}
