import { Button, Field, Input } from '@brxsys/ui-kit'
import { useState, type FormEvent } from 'react'
import { appUrl, open } from '../modals'
import { useChatUi, useUiContext, useUiSize } from './useUi'

type Params = { question: string; placeholder?: string }
type Answer = { text: string }

/**
 * The UI `form` (`/ui/form`): a question of the agent's, as a block in its reply. What the user
 * sends becomes their next message, which the agent goes on from, so a form must never ask for a
 * secret. It takes one answer, and shows it from then on. The text can also come from a system modal,
 * which a UI opens like any page.
 */
export function FormUi() {
  const ui = useChatUi()
  const { context, error } = useUiContext(ui)
  const [text, setText] = useState('')
  const [sending, setSending] = useState(false)
  const [refused, setRefused] = useState<string | null>(null)
  const content = useUiSize<HTMLDivElement>(ui, context !== null || error !== null)

  if (!ui) return <p>The agent shows this page in its chat.</p>
  const params = context?.params as Params | undefined
  const answer = context?.answered ? (context.answer as Answer) : null

  const send = async (event: FormEvent) => {
    event.preventDefault()
    if (!text.trim()) return
    setSending(true)
    setRefused(null)
    try {
      // The page hears of its own answer like of one given elsewhere.
      await ui.answer({ text: text.trim() } satisfies Answer)
    } catch (err) {
      setRefused(err instanceof Error ? err.message : String(err))
    }
    setSending(false)
  }

  const write = async () => {
    setRefused(null)
    const outcome = await open(appUrl('modal'), { size: 'small', data: { question: params?.question } })
    if (outcome.kind === 'error') setRefused(outcome.error)
    if (outcome.kind === 'result') setText((outcome.result as Answer).text)
  }

  return (
    <div ref={content} className="form-ui">
      {error !== null && <p role="alert">{error}</p>}
      {params && answer && (
        <>
          <span className="form-ui-question">{params.question}</span>
          <span data-testid="answer">{answer.text}</span>
        </>
      )}
      {params && !answer && (
        <form onSubmit={(event) => void send(event)}>
          <Field label={params.question} error={refused}>
            <Input
              variant="raised"
              value={text}
              placeholder={params.placeholder}
              invalid={refused !== null}
              onChange={(event) => setText(event.target.value)}
            />
          </Field>
          <div className="demo-row">
            <Button type="submit" variant="primary" disabled={sending || !text.trim()}>
              Send
            </Button>
            <Button onClick={() => void write()}>Write in a modal</Button>
          </div>
        </form>
      )}
    </div>
  )
}
