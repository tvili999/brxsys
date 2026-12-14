import { isToolResults, type Answers, type Message } from '../api'

/** The tool a reply asks the user questions with (see `ask.rs`). */
export const ASK_TOOL = 'ask_user'

/** A question as the call asks it, with what it left out filled in. */
export type Question = {
  id: string
  /** A few words over the question; may be empty. */
  header: string
  /** Markdown. */
  question: string
  /** One of the options, any of them, or a written answer. */
  kind: 'single' | 'multiple' | 'text'
  options: { label: string; description: string }[]
  /** The labels of the options the agent recommends, and why. */
  recommended: string[]
  why: string
  /** The user may also write an answer of their own. */
  allowOther: boolean
}

/** How the questions of a call were answered: with the answers sent from its card, or with a
 * message the user wrote instead. */
export type Answered = Answers | 'message'

/** The call's questions, as far as they can be shown; null when it has none. */
export function parseQuestions(input: Record<string, unknown>): Question[] | null {
  if (!Array.isArray(input.questions)) return null
  const string = (value: unknown) => (typeof value === 'string' ? value : '')
  const questions = input.questions.flatMap((value: unknown): Question[] => {
    if (!value || typeof value !== 'object') return []
    const question = value as Record<string, unknown>
    const options = (Array.isArray(question.options) ? question.options : []).flatMap((option: unknown) =>
      option && typeof option === 'object' && typeof (option as { label?: unknown }).label === 'string'
        ? [{ label: (option as { label: string }).label, description: string((option as { description?: unknown }).description) }]
        : [],
    )
    const kind = question.kind === 'single' || question.kind === 'multiple' ? question.kind : 'text'
    return [
      {
        id: string(question.id),
        header: string(question.header),
        question: string(question.question),
        // Options to pick from, or else something to write.
        kind: options.length > 0 ? kind : 'text',
        options,
        recommended: Array.isArray(question.recommended) ? question.recommended.filter((label) => typeof label === 'string') : [],
        why: string(question.why),
        allowOther: question.allow_other === true,
      },
    ]
  })
  return questions.length > 0 ? questions : null
}

/** How each call that asked the user questions was answered, by call id: by the first message the
 * user sent after it. A call that isn't there has no answer yet. Notes and summaries aren't the
 * user's answers. */
export function answeredCalls(messages: Pick<Message, 'role' | 'content'>[]): Map<string, Answered> {
  const answered = new Map<string, Answered>()
  let asked: string[] = []
  for (const message of messages) {
    if (message.role === 'assistant') {
      for (const block of message.content) if (block.type === 'tool_use' && block.name === ASK_TOOL) asked.push(block.id)
      continue
    }
    if (asked.length === 0 || isToolResults(message)) continue
    const said = message.content.filter(
      (block) => !(block.type === 'text' && (block.note !== undefined || block.compaction || block.approvals)),
    )
    if (said.length === 0) continue
    const answers = said.find((block) => block.type === 'text' && block.answers)
    for (const call of asked) {
      answered.set(call, answers?.type === 'text' && answers.answers?.call === call ? answers.answers : 'message')
    }
    asked = []
  }
  return answered
}
