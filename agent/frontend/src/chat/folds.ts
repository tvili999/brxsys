import { isToolResults, type ContentBlock, type Fold, type Message } from '../api'

/** Folded work in the conversation (see `folds.rs`). The user's messages and the final answer of each
 * turn stay in view, as the model has them; the rest of it is under a line. */

/** The session's folds, and what gives the model all of one again. */
export type FoldsInfo = { folds: Fold[]; onUnfold: (number: number) => Promise<void> }

/** Where a message is in folded work. */
export type InFold = {
  fold: Fold
  /** It's the final answer of its turn, whose text stays. */
  answer: boolean
}

/** The messages in folded work, by id. */
export function foldedMessages(messages: Message[], folds: Fold[]): Map<number, InFold> {
  const folded = new Map<number, InFold>()
  for (const fold of folds) {
    const last = messages.findLastIndex((message) => message.id <= fold.last_message)
    /** Nothing was answered after it in its turn. */
    let final = true
    for (let at = last; at >= 0 && messages[at].id >= fold.first_message; at--) {
      const message = messages[at]
      folded.set(message.id, { fold, answer: message.role === 'assistant' && final })
      if (message.role === 'assistant') final = false
      else if (!isToolResults(message)) final = true
    }
  }
  return folded
}

/** The fold that has this block of a message in its work, if one does. */
export function workOf(at: InFold | undefined, role: Message['role'], block: ContentBlock): Fold | undefined {
  if (!at || role !== 'assistant') return undefined
  return at.answer && block.type === 'text' ? undefined : at.fold
}

/** What a fold's line says: "Folded: 37.5k → 1.6k tokens". */
export function foldLabel(fold: Fold): string {
  return `Folded: ${size(fold.tokens_before)} → ${size(fold.tokens_after)} tokens`
}

const size = (tokens: number) => (tokens < 1000 ? `${tokens}` : `${(tokens / 1000).toFixed(tokens < 99_950 ? 1 : 0)}k`)
