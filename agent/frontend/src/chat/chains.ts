import type { ContentBlock, FileBlock, Fold, Message, PackageUi, ServedBy, ThinkingBlock, ToolUseBlock } from '../api'
import { workOf, type InFold } from './folds'

/** Blocks said in one place: a stored message, or the reply as it comes. */
export type Source = {
  /** Unique among the sources, and the same for a message as long as it shows. */
  key: string
  role: Message['role']
  blocks: ContentBlock[]
  /** The run goes on: its calls without a result run now or wait their turn. */
  running: boolean
  /** The reply, still coming: its last text ends in a caret, or there are dots before its first block. */
  writing?: boolean
  /** The folded work it's in. */
  folded?: InFold
  /** What answered a stored reply. */
  servedBy?: ServedBy
  /** UIs made in its turn that no reply links: they show after it. */
  uis?: PackageUi[]
}

/** A block of a chain: one of its calls, or reasoning between them. */
export type ChainEntry = {
  key: string
  role: Message['role']
  block: ToolUseBlock | ThinkingBlock
  running: boolean
  /** It's in the reply rather than a stored message. */
  reply: boolean
  /** The fold it's in the work of. */
  fold?: Fold
}

/** What the conversation shows, in order. Each has a key that stays the same when the reply is
 * stored, so nothing in it remounts then. */
export type Piece = (
  | {
      kind: 'block'
      role: Message['role']
      block: ContentBlock
      running: boolean
      /** The reply's last block, still coming. */
      writing: boolean
      /** How many of its message's texts a compaction kept for the run that answered them. */
      kept: number
      /** What answered the reply, on its last text that shows. */
      servedBy?: ServedBy
    }
  /** The dots of a reply that has said nothing yet. */
  | { kind: 'writing'; role: Message['role'] }
  /** The files attached to a message, in a row: those of one message together. */
  | { kind: 'files'; role: Message['role']; files: FileBlock[]; source: string }
  /** UIs a turn made and never linked, below its last reply. */
  | { kind: 'uis'; uis: PackageUi[] }
  /** Two or more calls in a row, with no visible text between them. */
  | {
      kind: 'chain'
      entries: ChainEntry[]
      /** It's the end of a run that goes on: more calls may come. */
      live: boolean
    }
) & {
  key: string
  /** It starts in the reply rather than a stored message. */
  reply: boolean
  /** The fold it's in the work of: it only shows once that's opened. */
  fold?: Fold
}

/**
 * The sources' blocks in order, with consecutive tool calls grouped into chains, across messages
 * (the results between them are skipped). Reasoning doesn't break a chain; any other block that
 * shows (text, a compaction, a watchdog's message, a package's note, an approvals note, attached
 * files) does, and
 * so does a call that shows as a card (`card`). A "chain" of one call stays as its blocks. A chain
 * is keyed by its first call, so it stays the same component while it grows and when the reply is
 * stored.
 *
 * `closed`: something comes after the sources (the user's message on its way, a compaction), so
 * a chain at their end is over too.
 */
export function buildPieces(
  sources: Source[],
  card: (block: ToolUseBlock, running: boolean) => boolean,
  closed = false,
): Piece[] {
  const pieces: Piece[] = []
  let chain: { entries: ChainEntry[]; reply: boolean } | null = null
  let dots: Piece | null = null
  /** The calls so far: one that's both stored and in the reply (for a moment) shows once. */
  const seen = new Set<string>()

  const blockPiece = (entry: ChainEntry): Piece => ({
    kind: 'block',
    key: entry.key,
    reply: entry.reply,
    fold: entry.fold,
    role: entry.role,
    block: entry.block,
    running: entry.running,
    writing: false,
    kept: 0,
  })

  /** Ends the open chain. One that something else comes after keeps no reasoning at its end: that
   * shows after it, where it was said, before what ends the chain. */
  const flush = (atEnd: boolean) => {
    if (!chain) return
    const { entries, reply } = chain
    chain = null
    const calls = entries.filter((entry) => entry.block.type === 'tool_use').length
    if (calls < 2) {
      for (const entry of entries) pieces.push(blockPiece(entry))
      return
    }
    let end = entries.length
    if (!atEnd) while (entries[end - 1].block.type !== 'tool_use') end--
    const live = atEnd && entries.some((entry) => entry.running)
    const first = entries.find((entry) => entry.block.type === 'tool_use')!
    pieces.push({ kind: 'chain', key: `chain:${(first.block as ToolUseBlock).id}`, reply, fold: first.fold, entries: entries.slice(0, end), live })
    for (const entry of entries.slice(end)) pieces.push(blockPiece(entry))
  }

  for (const source of sources) {
    const reply = source.writing ?? false
    const shown = source.blocks.filter((block) => block.type !== 'tool_result')
    if (source.writing && shown.length === 0) {
      dots = { kind: 'writing', key: `${source.key}:writing`, reply, role: source.role }
      continue
    }
    const kept = shown.filter(isKeptAnswered).length
    const lastText = shown.findLastIndex((block) => block.type === 'text' && block.text.trim() !== '')
    shown.forEach((block, index) => {
      if (block.type === 'tool_use') {
        if (seen.has(block.id)) return
        seen.add(block.id)
      }
      const key = block.type === 'tool_use' ? `call:${block.id}` : `${source.key}:${index}`
      const fold = workOf(source.folded, source.role, block)
      const entry = { key, role: source.role, running: source.running, reply, fold }
      if (block.type === 'tool_use' && !card(block, source.running)) {
        chain ??= { entries: [], reply }
        chain.entries.push({ ...entry, block })
        return
      }
      if (block.type === 'thinking' && chain) {
        chain.entries.push({ ...entry, block })
        return
      }
      if (block.type === 'file') {
        flush(false)
        const last = pieces.at(-1)
        if (last?.kind === 'files' && last.source === source.key) last.files.push(block)
        else pieces.push({ kind: 'files', key, reply, role: source.role, files: [block], source: source.key })
        return
      }
      // Shown nowhere: shown where it was said (`kept`), or a kind of block this page doesn't know.
      if ((block.type === 'text' && block.kept) || block.type === 'unknown') return
      // Nothing to see yet: a chain doesn't end for it.
      if (chain && block.type === 'text' && !block.text.trim() && !block.compaction && block.watchdog === undefined && block.note === undefined && !block.approvals)
        return
      flush(false)
      pieces.push({
        kind: 'block',
        key,
        reply,
        fold,
        role: source.role,
        block,
        running: source.running,
        writing: (source.writing ?? false) && index === shown.length - 1,
        kept,
        servedBy: index === lastText ? source.servedBy : undefined,
      })
    })
    if (source.uis?.length) {
      flush(false)
      pieces.push({ kind: 'uis', key: `${source.key}:uis`, reply, uis: source.uis })
    }
  }
  flush(!closed)
  // Between the calls of a chain that goes on, the reply has said nothing yet: the chain shows
  // that it's at work. Dots under it would come and go with each call and move the conversation.
  const end = pieces.at(-1)
  if (dots && !(end?.kind === 'chain' && end.live)) pieces.push(dots)
  return pieces
}

/** Whether it's the text of a message a compaction by itself kept for the run that answers it:
 * shown above the divider, where it was said, though the model still has it word for word. */
export function isKeptAnswered(block: ContentBlock): boolean {
  return block.type === 'text' && (block.kept === 'request' || block.kept === 'new')
}
