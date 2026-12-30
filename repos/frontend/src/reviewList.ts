import { askFor, type Answer, type Known, type System, type Trouble } from './open'
import { eachOnce, EVERY_OPEN_ONE, isSameFilter, pathOfPage, readReviewPage, type Filter, type ListedReview, type ReviewPage } from './reviews'

export type ReviewListState = {
  filter: Filter
  reviews: ListedReview[] | null
  next: string | null
  step: 'loading' | 'adding' | 'refreshing' | null
  trouble: Trouble | null
  addingTrouble: Trouble | null
}

export class ReviewList {
  private state: ReviewListState = { filter: EVERY_OPEN_ONE, reviews: null, next: null, step: null, trouble: null, addingTrouble: null }
  private readonly listeners = new Set<() => void>()
  private asking = new AbortController()
  private pages = 1
  private readonly system: System
  private readonly provider: Known
  private readonly project: string
  private readonly onListed: (addresses: string[]) => void

  constructor(system: System, provider: Known, project: string, onListed: (addresses: string[]) => void) {
    this.system = system
    this.provider = provider
    this.project = project
    this.onListed = onListed
  }

  readonly subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => void this.listeners.delete(listener)
  }

  readonly snapshot = () => this.state

  open(filter: Filter): () => void {
    if (isSameFilter(filter, this.state.filter) && this.state.reviews) void this.refresh()
    else void this.load(filter)
    return () => {
      this.asking.abort()
      this.show({ step: null })
    }
  }

  filterBy(filter: Filter) {
    if (!isSameFilter(filter, this.state.filter)) void this.load(filter)
  }

  retry() {
    this.show({ trouble: null })
    return this.load(this.state.filter)
  }

  dropForConnecting() {
    this.show({ reviews: null, next: null })
  }

  async addMore() {
    const { step, next, reviews } = this.state
    if (next === null || !reviews || step === 'loading' || step === 'adding') return
    const signal = this.start({ step: 'adding', addingTrouble: null })
    const answer = await this.ask(next, signal)
    if (signal.aborted) return
    if (!answer.ok) return this.show({ step: null, addingTrouble: answer.trouble })
    this.pages++
    this.show({ step: null, reviews: eachOnce([...reviews, ...answer.value.reviews]), next: answer.value.next })
    this.onListed(answer.value.reviews.map(({ url }) => url))
  }

  async refresh() {
    const { step, reviews, trouble, filter } = this.state
    if (step !== null) return
    if (!reviews) return trouble?.kind === 'connect' ? undefined : this.load(filter)
    const signal = this.start({ step: 'refreshing' })
    const found: ListedReview[] = []
    let next: string | null = null
    let pages = 0
    do {
      const answer: Answer<ReviewPage> = await this.ask(next, signal)
      if (signal.aborted) return
      if (!answer.ok) return this.show({ step: null, trouble: answer.trouble })
      found.push(...answer.value.reviews)
      next = answer.value.next
      pages++
    } while (next !== null && pages < this.pages)
    this.take({ reviews: eachOnce(found), next }, pages)
  }

  private async load(filter: Filter) {
    const signal = this.start({ filter, step: 'loading' })
    const answer = await this.ask(null, signal)
    if (signal.aborted) return
    if (answer.ok) this.take(answer.value, 1)
    else this.show({ step: null, reviews: null, next: null, trouble: answer.trouble })
  }

  private take({ reviews, next }: ReviewPage, pages: number) {
    this.pages = pages
    this.show({ step: null, reviews, next, trouble: null, addingTrouble: null })
    this.onListed(reviews.map(({ url }) => url))
  }

  private start(more: Partial<ReviewListState>): AbortSignal {
    this.asking.abort()
    this.asking = new AbortController()
    this.show(more)
    return this.asking.signal
  }

  private ask(page: string | null, signal: AbortSignal) {
    return askFor(this.system, this.provider, pathOfPage(this.project, this.state.filter, page), readReviewPage, signal)
  }

  private show(more: Partial<ReviewListState>) {
    this.state = { ...this.state, ...more }
    this.listeners.forEach((listener) => listener())
  }
}
