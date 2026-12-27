import { openMicrophone, type Microphone, type SpeechProblem } from '@brxsys/client'
import { Banner, Button } from '@brxsys/ui-kit'
import { useCallback, useEffect, useRef, useState } from 'react'
import { api, type ChosenRecognizer, type VoicePreferences } from './api'
import type { Language } from './voice/recognition'

const SAMPLES_PER_SECOND = 16_000
/** How long a recording is, and must be at least, in seconds (see the backend's `own_voice.rs`). */
const SECONDS = 15
const MIN_SECONDS = 6

/** What to read aloud: some 15 seconds, with many different sounds. */
const TEXTS: Record<Language, string> = {
  en: 'This is my voice, as I talk on an ordinary day. In the morning I drink a cup of tea by the window and watch the birds in the garden. Later I write a few letters, call an old friend, and think about what we should cook for dinner tonight.',
  hu: 'Ez az én hangom, ahogy egy átlagos napon beszélek. Reggel megiszom egy csésze teát az ablaknál, és nézem a madarakat a kertben. Később megírok néhány levelet, felhívom egy régi barátomat, és kitalálom, mit főzzünk ma este vacsorára.',
}

const PROBLEMS: Record<string, string> = {
  refused: 'The microphone isn’t allowed here. Allow it for this site in the browser, then try again.',
  insecure: 'The browser gives the microphone only to pages opened over HTTPS.',
  'no-microphone': 'No microphone was found, or it stopped working. Connect one, then try again.',
}

const explain = (err: unknown) =>
  err instanceof Error ? err.message : (PROBLEMS[(err as SpeechProblem | null)?.kind ?? ''] ?? 'The recording failed. Try again.')

/** Tells the other tabs when the recording changes: whether there's one now. */
const CHANGES = 'agent.own-voice'

type State = 'idle' | 'opening' | 'recording' | 'saving'

function joined(pieces: readonly Int16Array[]): Int16Array<ArrayBuffer> {
  const all = new Int16Array(pieces.reduce((sum, { length }) => sum + length, 0))
  let at = 0
  for (const piece of pieces) {
    all.set(piece, at)
    at += piece.length
  }
  return all
}

/** The user's own voice, for the voice panel to listen to them alone: to record, hear back and delete.
 * `recognizer` changes when another one is chosen. */
export function OwnVoice({ recognizer: chosen }: { recognizer: string }) {
  const [loaded, setLoaded] = useState<{ preferences: VoicePreferences; recognizer: ChosenRecognizer | null } | null>(null)
  const [state, setState] = useState<State>('idle')
  const [seconds, setSeconds] = useState(0)
  const [error, setError] = useState<{ title: string; message: string } | null>(null)
  const [recorded, setRecorded] = useState(false)
  /** The recording as a file, to hear it. */
  const [audio, setAudio] = useState<string | null>(null)
  const [attempt, setAttempt] = useState(0)
  const microphone = useRef<Microphone | null>(null)
  const pieces = useRef<Int16Array[]>([])
  const gone = useRef(false)
  /** The recording that's being made; another number once it's over. */
  const recordingNow = useRef(0)

  useEffect(() => {
    let current = true
    Promise.all([api.voice.preferences(), api.voice.recognizer()]).then(
      ([preferences, recognizer]) => {
        if (!current) return
        setLoaded({ preferences, recognizer })
        setRecorded(preferences.own_voice)
      },
      (err: unknown) => current && setError({ title: 'Couldn’t load your voice', message: explain(err) }),
    )
    return () => {
      current = false
    }
  }, [chosen, attempt])

  // Set again on a remount, as the effect's cleanup runs for that too.
  useEffect(() => {
    gone.current = false
    return () => {
      gone.current = true
      microphone.current?.close()
      microphone.current = null
    }
  }, [])

  const changes = useRef<BroadcastChannel | null>(null)
  useEffect(() => {
    const channel = new BroadcastChannel(CHANGES)
    channel.onmessage = ({ data }: MessageEvent<boolean>) => {
      setRecorded(data)
      setAttempt((n) => n + 1)
    }
    changes.current = channel
    return () => channel.close()
  }, [])

  useEffect(() => {
    if (!recorded) return
    let url: string | null = null
    let current = true
    api.voice.ownVoice().then(
      (file) => {
        if (!current) return
        url = URL.createObjectURL(file)
        setAudio(url)
      },
      (err: unknown) => current && setError({ title: 'Couldn’t load the recording', message: explain(err) }),
    )
    return () => {
      current = false
      if (url) URL.revokeObjectURL(url)
      setAudio(null)
    }
  }, [recorded, attempt])

  const close = () => {
    microphone.current?.close()
    microphone.current = null
  }

  const save = useCallback(async () => {
    if (!microphone.current) return
    close()
    setState('saving')
    try {
      await api.voice.keepOwnVoice(joined(pieces.current).slice(0, SECONDS * SAMPLES_PER_SECOND))
      setRecorded(true)
      // The new one is loaded, also in place of another.
      setAttempt((n) => n + 1)
      changes.current?.postMessage(true)
    } catch (err) {
      setError({ title: 'The recording wasn’t kept', message: explain(err) })
    }
    pieces.current = []
    setState('idle')
  }, [])

  const record = async () => {
    setError(null)
    setSeconds(0)
    setState('opening')
    pieces.current = []
    const recording = ++recordingNow.current
    let samples = 0
    const onSound = (sound: Int16Array) => {
      if (!microphone.current) return
      pieces.current.push(sound)
      samples += sound.length
      setSeconds(samples / SAMPLES_PER_SECOND)
      if (samples >= SECONDS * SAMPLES_PER_SECOND) void save()
    }
    const onLost = () => {
      close()
      setState('idle')
      setError({ title: 'The recording stopped', message: PROBLEMS['no-microphone'] })
    }
    try {
      const opened = await openMicrophone(onSound, onLost)
      // Cancelled meanwhile.
      if (gone.current || recording !== recordingNow.current) return opened.close()
      microphone.current = opened
      setState('recording')
    } catch (err) {
      if (recording !== recordingNow.current) return
      setState('idle')
      setError({ title: 'Couldn’t record', message: explain(err) })
    }
  }

  const cancel = () => {
    recordingNow.current++
    close()
    pieces.current = []
    setState('idle')
  }

  const remove = async () => {
    setError(null)
    setState('saving')
    try {
      await api.voice.deleteOwnVoice()
      setRecorded(false)
      changes.current?.postMessage(false)
    } catch (err) {
      setError({ title: 'Couldn’t delete the recording', message: explain(err) })
    }
    setState('idle')
  }

  const failed = error && (
    <Banner
      className="settings-banner"
      title={error.title}
      actions={
        loaded ? undefined : (
          <Button
            onClick={() => {
              setError(null)
              setAttempt((n) => n + 1)
            }}
          >
            Try again
          </Button>
        )
      }
    >
      {error.message}
    </Banner>
  )
  if (!loaded) return failed

  const { preferences, recognizer } = loaded
  const language = preferences.language ?? (/^hu\b/i.test(navigator.language) ? 'hu' : 'en')
  const unable =
    recognizer === null
      ? 'The browser’s own recognition records by itself, so it can’t do this. Choose a speech-to-text provider’s model above that can.'
      : recognizer.ready === null
        ? 'The recognizer chosen above isn’t there now.'
        : !recognizer.ready.one_voice
          ? 'The recognizer chosen above can’t do this now. If its provider has a model for one voice, download it in the provider’s settings.'
          : null
  const recording = state === 'recording' || state === 'opening'
  return (
    <section className="settings-voice" aria-labelledby="own-voice">
      <h3 id="own-voice">Only listen to my voice</h3>
      <p>
        With a recording of your voice, the voice panel ignores other people, a film or noise. It’s for you alone, and
        the only audio that’s ever kept: here in the agent, until you delete it. Only the speech-to-text provider gets it,
        while it listens to you.
      </p>
      {unable && (
        <Banner tone="peach" className="settings-banner" title={recorded ? 'The voice panel hears everyone now' : 'Not possible now'}>
          {unable}
        </Banner>
      )}
      {recording ? (
        <>
          <p>Read this aloud, as you normally talk:</p>
          <blockquote lang={language}>{TEXTS[language]}</blockquote>
          <progress value={Math.min(seconds, SECONDS)} max={SECONDS} aria-label="Recording" />
          <div className="settings-voice-buttons">
            <Button variant="primary" disabled={seconds < MIN_SECONDS} onClick={() => void save()}>
              Done
            </Button>
            <Button onClick={cancel}>Cancel</Button>
            <span role="status">
              {state === 'opening'
                ? 'Starting…'
                : seconds < MIN_SECONDS
                  ? `Recording: at least ${MIN_SECONDS} seconds are needed`
                  : 'Recording'}
            </span>
          </div>
        </>
      ) : (
        <>
          {recorded && audio && <audio controls src={audio} aria-label="Your recorded voice" />}
          <div className="settings-voice-buttons">
            <Button loading={state === 'saving'} disabled={state !== 'idle' || unable !== null} onClick={() => void record()}>
              {recorded ? 'Record again' : 'Record my voice'}
            </Button>
            {recorded && (
              <Button variant="soft-danger" disabled={state !== 'idle'} onClick={() => void remove()}>
                Delete the recording
              </Button>
            )}
          </div>
        </>
      )}
      {failed}
    </section>
  )
}
