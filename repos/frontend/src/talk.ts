import { findArrived, findTried, sameBefore, sameText } from './arrived'
import { ask, readComment, readDiscussion, readDiscussions, type Answered, type At, type Comment, type Discussion, type Discussions, type Failed } from './discussions'
import type { Draft, Drafts } from './drafts'

/** How it stands with a draft that was sent. One without any is still being written. */
export type Status =
  | { kind: 'sending' }
  /** There was no answer: looking whether it arrived. */
  | { kind: 'looking' }
  /** It can't be looked now, so it can't be sent again either. */
  | { kind: 'unclear'; said: string; connect: string | null }
  /** It isn't there, so it can be sent again. */
  | { kind: 'missing' }
  | { kind: 'refused'; said: string; connect: string | null }

export type TalkState = {
  /** Null until they've come. */
  list: Discussions | null
  /** Why the last asking failed. */
  problem: Failed | null
  sending: ReadonlyMap<string, Status>
  /** What went wrong with resolving or deleting, by the discussion. */
  problems: ReadonlyMap<string, { said: string; connect: string | null }>
}

export type Clock = {
  now: () => number
  wait: (ms: number) => Promise<void>
  /** Waits until the page is in sight. */
  seen: () => Promise<void>
}
export const clock: Clock = {
  now: () => Date.now(),
  wait: (ms) => new Promise((done) => setTimeout(done, ms)),
  async seen() {
    while (document.hidden) await new Promise((done) => document.addEventListener('visibilitychange', done, { once: true }))
  },
}

/** When to look for a comment that wasn't answered: at once, and as it can arrive late, again. */
export const LOOK_AFTER_MS = [0, 3000, 8000]
/** After this long, sending is over in every tab: the viewer's and the provider's limits are shorter. */
const SENDING_MS = 90_000
const LOOK_AGAIN_MS = 5000

/** The discussions of an opened merge request, and everything that's sent to them. */
export class Talk {
  private state: TalkState = { list: null, problem: null, sending: new Map(), problems: new Map() }
  /** As answered, without what's only shown already. */
  private list: Discussions | null = null
  private readonly resolving = new Map<string, boolean>()
  private readonly erasing = new Set<string>()
  /** Comments that drafts became. */
  private readonly taken = new Set<string>()
  /** Drafts that this page didn't send itself. */
  private readonly fromElsewhere = new Set<string>()
  private readonly listeners = new Set<() => void>()
  /** Counts the askings, of which only the newest answer counts, and what was changed since. */
  private asked = 0
  private answered = 0
  private changes = 0
  private lookingAgain = false
  private stopped = false
  private readonly at: At
  private readonly drafts: Drafts
  private readonly clock: Clock

  constructor(at: At, drafts: Drafts, time: Clock = clock) {
    this.at = at
    this.drafts = drafts
    this.clock = time
  }

  readonly subscribe = (listener: () => void) => {
    this.listeners.add(listener)
    return () => void this.listeners.delete(listener)
  }

  readonly snapshot = () => this.state

  /** Nothing is asked by itself any more. */
  stop() {
    this.stopped = true
  }

  start() {
    this.stopped = false
    void this.refresh()
  }

  /** Asks for the discussions again. Says whether that worked. */
  async refresh(): Promise<boolean> {
    const mine = ++this.asked
    const changes = this.changes
    const answer = await ask(this.at, 'discussions', readDiscussions)
    // It can be from before a change that was made meanwhile.
    if (answer.ok && changes !== this.changes) return this.refresh()
    if (!answer.ok) {
      if (mine > this.answered) this.show({ problem: answer })
      return false
    }
    // A newer answer was taken already.
    if (mine < this.answered) return true
    this.answered = mine
    this.list = { ...answer.value, discussions: reuse(this.list?.discussions ?? [], answer.value.discussions) }
    this.recognise(this.list.discussions)
    this.show({ problem: null })
    return true
  }

  /** Sends a draft, once. One that may have arrived already is looked for first. */
  async send(id: string) {
    let draft = this.drafts.get(id)
    if (!draft?.body.trim() || !this.list) return
    const status = statusOf(this.state, draft)
    if (status?.kind === 'sending' || status?.kind === 'looking') return
    const before = draft.sent?.before ?? sameBefore(draft, this.list.discussions)
    if (draft.sent || draft.tried) {
      this.drafts.put({ ...draft, sent: draft.sent ?? { at: this.clock.now(), before } })
      if (!(await this.look(id, [0]))) return
      const late = findTried(draft, this.list.discussions, this.taken)
      if (late) {
        this.taken.add(late.comment.id)
        if (sameText(late.comment.body, draft.body)) return this.done(id)
        // The comment is there with the earlier text, so it gets the new one.
        draft = { ...draft, kind: 'edit', discussion: late.discussion, comment: late.comment.id, tried: undefined }
      }
    }
    this.fromElsewhere.delete(id)
    this.drafts.put({ ...draft, sent: { at: this.clock.now(), before } })
    this.mark(id, { kind: 'sending' })
    const answer = await this.post(draft)
    if (answer.ok) return this.arrived(draft, answer.value)
    // Asking for the others found it meanwhile.
    if (!this.drafts.get(id)) return
    if (answer.unsure) return void (await this.look(id, LOOK_AFTER_MS))
    this.drafts.put(draft)
    this.mark(id, { kind: 'refused', said: answer.said, connect: answer.connect })
  }

  /** Looks whether a draft arrived, when that couldn't be done before. */
  async lookAgain(id: string) {
    await this.look(id, [0])
  }

  /** The user goes on writing a draft that was sent, but isn't there. */
  reopen(id: string) {
    const draft = this.drafts.get(id)
    if (draft?.sent) {
      const { sent, body, tried = [] } = draft
      // Another new text for a comment does no harm.
      this.drafts.put({ ...draft, sent: null, ...(draft.kind !== 'edit' && { tried: [...tried, { ...sent, body }] }) })
    }
    this.mark(id, null)
  }

  /** Says whether that worked. */
  async resolve(discussion: Discussion, resolved: boolean): Promise<boolean> {
    const { id } = discussion
    if (this.resolving.has(id)) return true
    this.resolving.set(id, resolved)
    this.show({ problems: without(this.state.problems, id) })
    const answer = await ask(this.at, path(id), readDiscussion, { method: 'PUT', body: { resolved } })
    this.changes++
    if (answer.ok) this.replace(id, () => answer.value)
    else if (answer.unsure) await this.refresh()
    this.resolving.delete(id)
    this.settled(id, answer, () => this.find(id)?.resolved === resolved)
    return !this.state.problems.has(id)
  }

  async erase(discussion: Discussion, comment: Comment) {
    const { id } = discussion
    if (this.erasing.has(comment.id)) return
    this.erasing.add(comment.id)
    this.show({ problems: without(this.state.problems, id) })
    const answer = await ask(this.at, path(id, comment.id), () => null, { method: 'DELETE' })
    this.changes++
    const left = (found: Discussion) => found.comments.filter((it) => it.id !== comment.id)
    if (answer.ok) this.replace(id, (found) => ({ ...found, comments: left(found) }))
    else if (answer.unsure) await this.refresh()
    this.erasing.delete(comment.id)
    this.settled(id, answer, () => !this.find(id)?.comments.some((it) => it.id === comment.id))
  }

  private post(draft: Draft): Promise<Answered<Discussion | Comment>> {
    const { kind, place, discussion, comment, body } = draft
    if (kind === 'start') {
      return ask(this.at, 'discussions', readDiscussion, { method: 'POST', body: { ...(place && { place: sendable(place) }), body } })
    }
    const method = kind === 'reply' ? 'POST' : 'PUT'
    return ask(this.at, path(discussion ?? '', kind === 'reply' ? '' : (comment ?? '')), readComment, { method, body: { body } })
  }

  private arrived(draft: Draft, made: Discussion | Comment) {
    this.changes++
    if ('comments' in made) {
      this.taken.add(made.comments[0].id)
      if (this.list && !this.find(made.id)) this.list = { ...this.list, discussions: [...this.list.discussions, made] }
    } else {
      this.taken.add(made.id)
      this.replace(draft.discussion ?? '', (found) => {
        const there = found.comments.some(({ id }) => id === made.id)
        const comments = there ? found.comments.map((it) => (it.id === made.id ? made : it)) : [...found.comments, made]
        return { ...found, comments }
      })
    }
    this.done(draft.id)
    this.show({})
  }

  /** Whether the draft isn't there, so that it can be sent. */
  private async look(id: string, after: number[]): Promise<boolean> {
    this.mark(id, { kind: 'looking' })
    let looked = false
    for (const ms of after) {
      if (ms) await this.clock.wait(ms)
      await this.clock.seen()
      if (this.stopped) {
        // Whoever shows the discussions next looks for it.
        this.mark(id, null)
        return false
      }
      looked = await this.refresh()
      if (!this.drafts.get(id)) return false
    }
    const { problem } = this.state
    this.mark(id, looked || !problem ? { kind: 'missing' } : { kind: 'unclear', said: problem.said, connect: problem.connect })
    return looked
  }

  /** Finds the drafts that arrived without an answer, also those of an earlier page or another tab. */
  private recognise(discussions: Discussion[]) {
    let waiting = false
    for (const draft of this.drafts.list()) {
      if (!draft.sent) continue
      const comment = findArrived(draft, discussions, this.taken)
      if (comment) {
        this.taken.add(comment.id)
        this.done(draft.id)
        continue
      }
      const status = this.state.sending.get(draft.id)
      if (!status) this.fromElsewhere.add(draft.id)
      if (status?.kind === 'unclear') this.mark(draft.id, { kind: 'missing' })
      // This page's own ones are followed by what sends them.
      if (!this.fromElsewhere.has(draft.id)) continue
      const over = this.clock.now() - draft.sent.at >= SENDING_MS
      this.mark(draft.id, { kind: over ? 'missing' : 'looking' })
      waiting ||= !over
    }
    if (waiting) void this.later()
  }

  private async later() {
    if (this.lookingAgain) return
    this.lookingAgain = true
    await this.clock.wait(LOOK_AGAIN_MS)
    await this.clock.seen()
    this.lookingAgain = false
    if (!this.stopped) await this.refresh()
  }

  private done(id: string) {
    this.fromElsewhere.delete(id)
    this.drafts.remove(id)
    this.mark(id, null)
  }

  private mark(id: string, status: Status | null) {
    const sending = without(this.state.sending, id)
    if (status) sending.set(id, status)
    this.show({ sending })
  }

  private settled(id: string, answer: Answered<unknown>, done: () => boolean) {
    if (answer.ok || (answer.unsure && done())) return this.show({})
    const { said, connect } = answer
    this.show({ problems: without(this.state.problems, id).set(id, { said, connect }) })
  }

  private find(id: string) {
    return this.list?.discussions.find((it) => it.id === id)
  }

  private replace(id: string, change: (found: Discussion) => Discussion) {
    if (!this.list) return
    const discussions = this.list.discussions.map((it) => (it.id === id ? change(it) : it))
    this.list = { ...this.list, discussions: discussions.filter(({ comments }) => comments.length > 0) }
  }

  private show(more: Partial<TalkState>) {
    this.state = { ...this.state, ...more, list: this.list && { ...this.list, discussions: this.list.discussions.flatMap(this.ahead) } }
    this.listeners.forEach((listener) => listener())
  }

  /** The discussion as it will be once what's on its way is done. */
  private readonly ahead = (discussion: Discussion): Discussion[] => {
    const resolved = this.resolving.get(discussion.id) ?? discussion.resolved
    const comments = discussion.comments.filter(({ id }) => !this.erasing.has(id))
    if (resolved === discussion.resolved && comments.length === discussion.comments.length) return [discussion]
    return comments.length > 0 ? [{ ...discussion, resolved, comments }] : []
  }
}

const LOOKING: Status = { kind: 'looking' }

/** How it stands with the draft. Null while it's being written. */
export function statusOf({ sending }: TalkState, draft: Draft): Status | null {
  const status = sending.get(draft.id) ?? null
  // Without one of its own, another tab is sending it, or an earlier page did.
  if (draft.sent) return status ?? LOOKING
  return status?.kind === 'refused' ? status : null
}

const path = (discussion: string, comment?: string) => {
  const parts = ['discussions', encodeURIComponent(discussion)]
  if (comment !== undefined) parts.push('comments')
  if (comment) parts.push(encodeURIComponent(comment))
  return parts.join('/')
}

const sendable = ({ lines, ...place }: NonNullable<Draft['place']>) => (lines ? { ...place, lines } : place)

function without<K, V>(map: ReadonlyMap<K, V>, key: K): Map<K, V> {
  const rest = new Map(map)
  rest.delete(key)
  return rest
}

/** The new discussions, with those from before that are still the same, so that they aren't drawn again. */
function reuse(before: Discussion[], now: Discussion[]): Discussion[] {
  const known = new Map(before.map((it) => [it.id, it]))
  return now.map((it) => {
    const old = known.get(it.id)
    return old && JSON.stringify(old) === JSON.stringify(it) ? old : it
  })
}
