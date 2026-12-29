import type { Discussion, Place } from './discussions'
import type { Draft } from './drafts'
import { nameOf, samePlace, spotOf, type Rows, type Spot } from './places'

/** Something at a place: a discussion, or a draft that starts one. */
export type Thing = {
  id: string
  place: Place | null
  spot: Spot
  discussion: Discussion | null
  /** Its text can be older than that in the drafts. */
  draft: Draft | null
}

/** What's in a file. */
export type FileTalk = { things: Thing[]; open: number; comments: number }

export type Grouped = {
  /** In the order of the files. Null for those without any. */
  files: (FileTalk | null)[]
  /** On the whole merge request, and in files that aren't there any more. */
  apart: Thing[]
  /** All of them in the order they're in on the page. */
  all: Thing[]
}

export const isOpen = ({ discussion }: Thing) => !!discussion?.resolvable && !discussion.resolved

/** Drafts that nothing was written in don't count yet. */
export const listed = ({ all }: Grouped) => all.filter(({ draft }) => !draft || draft.body.trim())

export const countComments = (count: number) => `${count} ${count === 1 ? 'comment' : 'comments'}`

/** Groups them again whenever there's something new, for one version of the changes. */
export class Grouping {
  private known = new Map<string, Place>()
  private last: Grouped | null = null
  private version: string

  constructor(version: string) {
    this.version = version
  }

  group(files: Rows[], discussions: Discussion[] | null, drafts: Draft[]): Grouped {
    const { version, known } = this
    this.last = groupThings({ files, version, discussions, drafts, known }, this.last)
    return this.last
  }
}

type Asked = {
  files: Rows[]
  /** The version that's shown. */
  version: string
  /** Null while they aren't known. */
  discussions: Discussion[] | null
  drafts: Draft[]
  /** The places that discussions had in this version. It's added to: they stay at them once there's a newer one. */
  known: Map<string, Place>
}

/** Sorts them to their places. What's the same as before stays the same object, so it isn't drawn again. */
export function groupThings({ files, version, discussions, drafts, known }: Asked, before: Grouped | null): Grouped {
  const things: Thing[] = []
  const add = (id: string, place: Place | null, outdated: boolean, more: Pick<Thing, 'discussion' | 'draft'>) => {
    things.push({ id, place, spot: spotOf(files, version, place, outdated), ...more })
  }
  for (const discussion of discussions ?? []) {
    let { place } = discussion
    if (place?.version === version) known.set(discussion.id, place)
    else place = known.get(discussion.id) ?? place
    add(discussion.id, place, discussion.outdated, { discussion, draft: null })
  }
  for (const draft of drafts) {
    // What was written for a comment that's gone can still be one of its own.
    const lost = draft.kind !== 'start' && discussions && !hasPlace(draft, discussions)
    if (draft.kind === 'start' || lost) add(draft.id, draft.place, true, { discussion: null, draft })
  }

  const old = new Map(before?.all.map((thing) => [thing.id, thing]))
  const kept = things.map((thing) => {
    const same = old.get(thing.id)
    return same && sameThing(same, thing) ? same : thing
  })
  const inFiles: Thing[][] = files.map(() => [])
  const apart = { whole: [] as Thing[], gone: [] as Thing[] }
  for (const thing of kept) {
    if (thing.spot.kind === 'apart') apart[thing.spot.why].push(thing)
    else inFiles[thing.spot.file].push(thing)
  }
  // Those that aren't at a line come after the lines.
  const rowOf = ({ spot }: Thing) => (spot.kind === 'lines' ? spot.to : Infinity)
  const grouped = inFiles.map((all, at): FileTalk | null => {
    if (!all.length) return null
    all.sort((a, b) => (rowOf(a) === rowOf(b) ? 0 : rowOf(a) - rowOf(b)))
    const last = before?.files[at]
    if (last && last.things.length === all.length && last.things.every((thing, i) => thing === all[i])) return last
    const comments = all.reduce((sum, { discussion }) => sum + (discussion?.comments.length ?? 0), 0)
    return { things: all, open: all.filter(isOpen).length, comments }
  })
  return {
    files: grouped,
    apart: [...apart.whole, ...apart.gone],
    all: [...apart.whole, ...grouped.flatMap((file) => file?.things ?? []), ...apart.gone],
  }
}

/** Whether the discussion of an answer, or the comment of a new text, is there. */
function hasPlace({ kind, discussion, comment }: Draft, discussions: Discussion[]): boolean {
  const found = discussions.find(({ id }) => id === discussion)
  return !!found && (kind === 'reply' || found.comments.some(({ id }) => id === comment))
}

function sameThing(a: Thing, b: Thing): boolean {
  if (a.discussion !== b.discussion || !samePlace(a.place, b.place) || JSON.stringify(a.spot) !== JSON.stringify(b.spot)) return false
  return a.draft === b.draft || (!!a.draft && !!b.draft && !a.draft.sent === !b.draft.sent && !a.draft.body.trim() === !b.draft.body.trim())
}

/** What it's about, and why it isn't at its lines. */
export function whereNow({ spot, place, draft }: Thing): { name: string; note: string | null } {
  if (draft && draft.kind !== 'start') return { name: 'For a comment that’s gone', note: null }
  const name = nameOf(place)
  if (spot.kind === 'lines' || spot.why === 'whole') return { name, note: null }
  switch (spot.why) {
    case 'gone':
      return { name: `${name} of ${place!.new_path}`, note: 'Outdated: the file isn’t in the changes any more.' }
    case 'outdated':
      return { name: `${name} of older changes`, note: 'Outdated: it’s about an older version of the changes.' }
    case 'newer':
      return { name: `${name} of the newer changes`, note: 'Show the new changes to see it at its place.' }
    case 'unshown':
      return { name, note: 'Nothing changed near it, so it isn’t shown here.' }
  }
}
