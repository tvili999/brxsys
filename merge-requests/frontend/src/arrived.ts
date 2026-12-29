import type { Comment, Discussion } from './discussions'
import type { Draft } from './drafts'

/** Services change the ends of lines, and what's around the text. */
const plain = (body: string) => body.replace(/\r\n?/g, '\n').trim()

export const sameText = (a: string, b: string) => plain(a) === plain(b)

/** The user's comments that already have the draft's text. One of them can't be the draft arriving. */
export function sameBefore(draft: Draft, discussions: Discussion[]): string[] {
  const own = discussions.flatMap(({ comments }) => comments).filter(({ mine }) => mine)
  return own.filter(({ body }) => sameText(body, draft.body)).map(({ id }) => id)
}

/** The comments that the draft can have become. */
function candidates(draft: Draft, discussions: Discussion[]): Comment[] {
  if (draft.kind !== 'start') {
    const comments = discussions.find(({ id }) => id === draft.discussion)?.comments ?? []
    return draft.kind === 'reply' ? comments : comments.filter(({ id }) => id === draft.comment)
  }
  const there = discussions.filter(({ place }) => {
    if (!place || !draft.place) return !place && !draft.place
    if (place.old_path !== draft.place.old_path && place.new_path !== draft.place.new_path) return false
    // In another version its line can have moved.
    return place.version !== draft.place.version || place.lines?.end.line === draft.place.lines?.end.line
  })
  return there.map(({ comments }) => comments[0])
}

/**
 * The comment that a sent draft became, or null when it isn't there. `taken` are comments that other
 * drafts became: two with the same text are two comments.
 */
export function findArrived(draft: Draft, discussions: Discussion[], taken: ReadonlySet<string>): Comment | null {
  const before = draft.kind === 'edit' ? [] : (draft.sent?.before ?? [])
  const found = candidates(draft, discussions).find(
    ({ id, mine, body }) => mine && sameText(body, draft.body) && !before.includes(id) && !taken.has(id),
  )
  return found ?? null
}
