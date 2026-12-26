import { listen, type Listening, type SpeechEvent, type SpeechProblem } from '@brxsys/client'
import { Banner, Button, Card, CardHeader, Select } from '@brxsys/ui-kit'
import { useEffect, useRef, useState } from 'react'
import type { Model } from './api'
import { session } from './session'

/** A phrase as it was recognized, with its delays in ms: from its end to its text, and what of that was
 * recognizing. */
type Phrase = { id: number; text: string; length: number; delay: number; took: number }

type State = 'off' | 'starting' | 'listening' | 'speech' | 'stopping'

const STATES: Record<State, string> = {
  off: '',
  starting: 'Loading the model… You can speak already.',
  listening: 'Listening. Say something.',
  speech: 'Hearing you…',
  stopping: 'Recognizing the last words…',
}

const MAX_PHRASES = 50

function explain(problem: SpeechProblem): string {
  switch (problem.kind) {
    case 'refused':
      return 'The microphone isn’t allowed here. Allow it for this site in the browser, then try again.'
    case 'insecure':
      return 'The browser gives the microphone only to pages on HTTPS or localhost.'
    case 'no-microphone':
      return 'No microphone was found, or it stopped working. Connect one, then try again.'
    case 'lost':
      return 'The connection was lost. Try again.'
    case 'provider':
      return `${problem.message}.`
  }
}

const seconds = (ms: number) => `${(Math.max(0, ms) / 1000).toFixed(1)} s`

/** Listens to the microphone with a model, as other packages do, and shows the phrases and how long
 * they took. */
export function MicrophoneTest({ models }: { models: Model[] }) {
  const [chosen, setChosen] = useState<string | null>(null)
  const [state, setState] = useState<State>('off')
  const [problem, setProblem] = useState<SpeechProblem | null>(null)
  const [phrases, setPhrases] = useState<Phrase[]>([])
  const listening = useRef<Listening | null>(null)
  const nextId = useRef(0)
  useEffect(() => () => listening.current?.abort(), [])

  const model = models.find(({ id }) => id === chosen) ?? models.at(0)
  const on = state !== 'off'

  const onEvent = (event: SpeechEvent) => {
    // While it stops, only the phrases matter.
    const show = (next: State) => setState((now) => (now === 'stopping' ? now : next))
    if (event.type === 'ready') setState((now) => (now === 'starting' ? 'listening' : now))
    else if (event.type === 'speech_started') show('speech')
    else if (event.type === 'speech_ended') show('listening')
    else if (event.type === 'phrase' && event.text) {
      const { text, start, end, took } = event
      const phrase = { id: nextId.current++, text, length: end - start, delay: Date.now() - end, took }
      setPhrases((before) => [...before, phrase].slice(-MAX_PHRASES))
    }
  }

  const start = () => {
    if (!model) return
    setProblem(null)
    setPhrases([])
    setState('starting')
    listening.current = listen({
      url: 'stt/v1/listen',
      token: session.token,
      start: { model: model.id },
      onEvent,
      onEnd: (problem) => {
        listening.current = null
        setState('off')
        setProblem(problem)
      },
    })
  }
  const stop = () => {
    setState('stopping')
    listening.current?.stop()
  }

  return (
    <Card>
      <CardHeader title="Microphone test" description="Speak, and see what’s understood and how soon. Nothing of it is kept." />
      <div className="test">
        {!model && !on ? (
          <p className="test-note">Download a model first.</p>
        ) : (
          <div className="test-controls">
            {models.length > 1 && (
              <Select aria-label="Model" value={model?.id} disabled={on} onChange={(event) => setChosen(event.target.value)}>
                {models.map(({ id, name }) => (
                  <option key={id} value={id}>
                    {name}
                  </option>
                ))}
              </Select>
            )}
            {on ? (
              <Button size="sm" loading={state === 'stopping'} disabled={state === 'stopping'} onClick={stop}>
                Stop
              </Button>
            ) : (
              <Button size="sm" onClick={start}>
                Start
              </Button>
            )}
            <span className="test-note" role="status">
              {STATES[state]}
            </span>
          </div>
        )}
        {problem && <Banner title="It stopped listening">{explain(problem)}</Banner>}
        {phrases.length > 0 && (
          <ol className="phrases" aria-label="Phrases" aria-live="polite">
            {phrases.map(({ id, text, length, delay, took }) => (
              <li key={id}>
                <p dir="auto">{text}</p>
                <p className="phrase-times">
                  {seconds(length)} of speech, text {seconds(delay)} after it ended, {seconds(took)} of that recognizing
                </p>
              </li>
            ))}
          </ol>
        )}
      </div>
    </Card>
  )
}
