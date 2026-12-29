import { Button, IconButton } from '@brxsys/ui-kit'
import { X } from '@brxsys/ui-kit/icons'
import { useEffect, useState, type ReactNode } from 'react'
import { api, type Provider, type VoiceRequest } from '../api'
import { EFFORT_LABELS, servedByLabel } from '../chat/models'
import { clock, type Call, type Entry } from './log'

/** All of an entry: for a call what it was sent and what it answered, for the others the event. */
export function Details({
  session,
  entry,
  text,
  start,
  providers,
  onClose,
}: {
  session: number
  entry: Entry
  /** What it wrote so far, for a call that runs. */
  text: string
  start: number
  providers: Provider[]
  onClose: () => void
}) {
  const { label, at, call, source } = entry
  return (
    <section className="voice-details" aria-label="Details">
      <header>
        <h4>
          {label} at {clock(at - start, true)}
        </h4>
        <IconButton label="Close the details" size="sm" variant="ghost" icon={<X />} onClick={onClose} />
      </header>
      <div className="voice-details-body">
        {call ? (
          <CallDetails
            key={call.started.id}
            session={session}
            call={call}
            timing={entry.timing}
            text={text}
            providers={providers}
          />
        ) : (
          <pre>{JSON.stringify(source, null, 2)}</pre>
        )}
      </div>
    </section>
  )
}

function CallDetails({
  session,
  call: { started, end },
  timing,
  text,
  providers,
}: {
  session: number
  call: Call
  timing: string
  text: string
  providers: Provider[]
}) {
  const [request, setRequest] = useState<VoiceRequest | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [attempt, setAttempt] = useState(0)
  useEffect(() => {
    const controller = new AbortController()
    api.voice.request(session, started.id, controller.signal).then(setRequest, (err: unknown) => {
      if (!controller.signal.aborted) setError(err instanceof Error ? err.message : String(err))
    })
    return () => controller.abort()
  }, [session, started.id, attempt])

  const finished = end?.kind === 'call_finished' ? end : null
  const effort = request?.effort ?? started.effort
  const answer = finished?.not_for_me ? '[not for me]' : end ? end.text : text
  return (
    <>
      <dl className="voice-facts">
        <Fact name="Model">
          {started.provider && started.model
            ? servedByLabel({ provider: started.provider, model: started.model }, providers)
            : 'None'}
        </Fact>
        <Fact name="Talked with">{started.branch ? 'The session, in a branch' : 'A separate model'}</Fact>
        <Fact name="Effort">{effort ? EFFORT_LABELS[effort] : 'The model’s default'}</Fact>
        {finished && <Fact name="Answered by">{servedByLabel(finished.served_by, providers)}</Fact>}
        <Fact name="Time">{timing}</Fact>
        {end && (
          <Fact name="Tokens">
            {finished?.usage
              ? `${finished.usage.input} in, ${finished.usage.output} out, ${finished.usage.cache_read} read from and ${finished.usage.cache_write} written to the cache`
              : 'Not known'}
          </Fact>
        )}
      </dl>
      {end?.kind === 'call_failed' && <Part title="Error">{end.error}</Part>}
      <Part title={end && !finished ? 'Answer until then' : 'Answer'}>{answer || (end ? 'None' : 'None yet')}</Part>
      {finished?.agenda && (
        <Part title="Agenda">{finished.agenda.map(({ state, text }) => `${state}: ${text}`).join('\n')}</Part>
      )}
      {finished?.message !== undefined && <Part title="For the session">{finished.message || 'Nothing any more'}</Part>}
      {finished?.looked_up && (
        <Part title="Tools it called">
          {finished.looked_up.map(({ name, refused }) => (refused ? `${name}: refused` : name)).join('\n')}
        </Part>
      )}
      {error !== null ? (
        <p className="voice-details-note" role="alert">
          Couldn’t load what was sent: {error}
          <Button
            size="sm"
            onClick={() => {
              setError(null)
              setAttempt(attempt + 1)
            }}
          >
            Try again
          </Button>
        </p>
      ) : request === null ? (
        <p className="voice-details-note" role="status">
          Loading what was sent…
        </p>
      ) : (
        <>
          {request.before === undefined ? (
            <Part title="System prompt">{request.system ?? 'None'}</Part>
          ) : (
            <Part title="Before the branch">
              {`The session’s system prompt and tools, and its messages: ${request.before}`}
            </Part>
          )}
          {request.messages.map(({ role, content }, index) => (
            <Part key={index} title={`${request.before === undefined ? 'Message' : 'In the branch, message'} ${index + 1}, ${role}`}>
              {content.map((block) => (block.type === 'text' ? block.text : JSON.stringify(block, null, 2))).join('\n\n')}
            </Part>
          ))}
          {request.tools?.map(({ name, description }) => (
            <Part key={name} title={`Tool ${name}`}>
              {description}
            </Part>
          ))}
        </>
      )}
    </>
  )
}

function Fact({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div>
      <dt>{name}</dt>
      <dd>{children}</dd>
    </div>
  )
}

function Part({ title, children }: { title: string; children: ReactNode }) {
  return (
    <>
      <h5>{title}</h5>
      <pre dir="auto">{children}</pre>
    </>
  )
}
