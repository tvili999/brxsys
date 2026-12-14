import { Button, Input, Pill, Textarea, cx } from '@brxsys/ui-kit'
import { MessageCircleQuestionMark } from '@brxsys/ui-kit/icons'
import { useId, useState, type FormEvent } from 'react'
import type { Answer, Answers } from '../api'
import type { Answered, Question } from './ask'
import { Markdown } from './Markdown'

/** What the user picked and wrote for a question, until they send it. */
type Draft = { selected: string[]; other: boolean; text: string }

const EMPTY: Draft = { selected: [], other: false, text: '' }

/** A reply's questions for the user (`ask_user`), in place of the call: a form while they wait for
 * the answers (peach, as it's the user's turn), then what the user answered, or that they wrote a
 * message instead. Questions answered once can't be answered again. */
export function AskUser({
  call,
  questions,
  answered,
  busy,
  onSubmit,
}: {
  call: string
  questions: Question[]
  /** How they were answered, once they were. */
  answered: Answered | undefined
  /** A run goes on, or a message is on its way: the answers can't be sent now. */
  busy: boolean
  onSubmit?: (answers: Answers) => void
}) {
  const [drafts, setDrafts] = useState<Record<string, Draft>>({})
  const id = useId()
  const draft = (question: Question) => drafts[question.id] ?? EMPTY
  const update = (question: Question, change: (draft: Draft) => Partial<Draft>) =>
    setDrafts((current) => {
      const was = current[question.id] ?? EMPTY
      return { ...current, [question.id]: { ...was, ...change(was) } }
    })

  // Each question's answer, if it has one: what the form sends.
  const answers: Answer[] = questions.flatMap((question) => {
    const { selected, other, text } = draft(question)
    const wrote = question.kind === 'text' || other ? text.trim() : ''
    if (selected.length === 0 && !wrote) return []
    return [{ id: question.id, ...(selected.length > 0 && { selected }), ...(wrote && { text: wrote }) }]
  })
  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (!busy && answers.length > 0) onSubmit?.({ call, answers })
  }

  const title =
    answered === undefined ? 'Questions for you' : answered === 'message' ? 'Answered in the chat' : 'Your answers'
  return (
    <article className={cx('chat-ask', answered === undefined && 'chat-ask--open')} aria-label={title}>
      <div className="chat-ask-head">
        <MessageCircleQuestionMark className="chat-ask-icon" aria-hidden />
        <span className="chat-ask-title">{title}</span>
      </div>
      {answered === undefined ? (
        <form className="chat-ask-form" onSubmit={submit}>
          {questions.map((question, index) => {
            const { selected, other, text } = draft(question)
            const single = question.kind === 'single'
            const control = cx('bx-checkbox', single && 'chat-ask-radio')
            return (
              <div key={index} className="chat-ask-question" role="group" aria-labelledby={`${id}-${index}`}>
                <QuestionText question={question} id={`${id}-${index}`} />
                {question.kind === 'text' ? (
                  <Textarea
                    className="chat-ask-textarea"
                    rows={3}
                    aria-label="Your answer"
                    value={text}
                    onChange={(event) => update(question, () => ({ text: event.target.value }))}
                  />
                ) : (
                  <div className="chat-ask-options">
                    {question.options.map((option) => (
                      <label key={option.label} className="bx-check-row chat-ask-option">
                        <input
                          type={single ? 'radio' : 'checkbox'}
                          name={`${id}-${index}`}
                          className={control}
                          checked={selected.includes(option.label)}
                          onChange={(event) =>
                            update(question, (was) =>
                              single
                                ? { selected: [option.label], other: false }
                                : {
                                    selected: event.target.checked
                                      ? [...was.selected, option.label]
                                      : was.selected.filter((label) => label !== option.label),
                                  },
                            )
                          }
                        />
                        <span className="bx-check-row-text">
                          <span className="bx-check-row-title">
                            {option.label}
                            {question.recommended.includes(option.label) && (
                              <Pill tone="accent" className="chat-ask-recommended">
                                Recommended
                              </Pill>
                            )}
                          </span>
                          {option.description && <span className="bx-check-row-description">{option.description}</span>}
                        </span>
                      </label>
                    ))}
                    {question.allowOther && (
                      <label className="bx-check-row chat-ask-option">
                        <input
                          type={single ? 'radio' : 'checkbox'}
                          name={`${id}-${index}`}
                          className={control}
                          checked={other}
                          onChange={(event) =>
                            update(question, () => (single ? { selected: [], other: true } : { other: event.target.checked }))
                          }
                        />
                        <span className="bx-check-row-text">
                          <span className="bx-check-row-title">Other…</span>
                        </span>
                      </label>
                    )}
                    {other && (
                      <Input
                        aria-label="Your own answer"
                        placeholder="Your own answer"
                        value={text}
                        onChange={(event) => update(question, () => ({ text: event.target.value }))}
                      />
                    )}
                  </div>
                )}
                {question.why && question.recommended.length > 0 && (
                  <p className="chat-ask-why">Recommended: {question.why}</p>
                )}
              </div>
            )
          })}
          <div className="chat-ask-actions">
            <Button type="submit" size="sm" variant="primary" disabled={busy || !onSubmit || answers.length === 0}>
              Send answers
            </Button>
          </div>
        </form>
      ) : (
        <div className="chat-ask-form">
          {questions.map((question, index) => (
            <div key={index} className="chat-ask-question">
              <QuestionText question={question} />
              {answered !== 'message' && (
                <AnswerText question={question} answer={answered.answers.find((answer) => answer.id === question.id)} />
              )}
            </div>
          ))}
        </div>
      )}
    </article>
  )
}

/** A question: its header, then its text. */
function QuestionText({ question, id }: { question: Question; id?: string }) {
  return (
    <div id={id} className="chat-ask-text">
      {question.header && <p className="chat-ask-header">{question.header}</p>}
      <Markdown text={question.question} />
    </div>
  )
}

/** What the user answered a question, read-only. */
function AnswerText({ question, answer }: { question: Question; answer: Answer | undefined }) {
  const said = [...(answer?.selected ?? [])]
  if (answer?.text) said.push(question.kind === 'text' ? answer.text : `Other: ${answer.text}`)
  if (said.length === 0) return <p className="chat-ask-answer chat-ask-answer--none">No answer</p>
  return <p className="chat-ask-answer">{said.join(', ')}</p>
}
