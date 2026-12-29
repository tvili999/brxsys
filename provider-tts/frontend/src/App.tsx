import { Banner, Button, Card, CardHeader, formatBytes, Pill } from '@brxsys/ui-kit'
import { useCallback, useEffect, useRef, useState } from 'react'
import { act, listVoices, type Action, type Voice } from './api'
import { usePlayer, type Playing } from './usePlayer'

/** How often the list is read again, in ms: a download's progress, and what changed elsewhere. */
const POLL_DOWNLOADING = 1000
const POLL_QUIET = 10_000

const message = (err: unknown) => (err instanceof Error ? err.message : String(err))

/** The package has only a settings page (`/settings`), which the system shows in its settings: the
 * voices, to download, try and remove. Downloads run in the backend, so they go on without it. */
export default function App() {
  const [voices, setVoices] = useState<Voice[] | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  /** Why the last click failed, shown at its voice. */
  const [actionError, setActionError] = useState<{ id: string; message: string } | null>(null)
  /** The voice a click is being carried out on. */
  const [busy, setBusy] = useState<string | null>(null)
  const player = usePlayer((id, err) => setActionError({ id, message: message(err) }))
  // An answer that comes after a newer one is old news.
  const latest = useRef(0)

  const load = useCallback(() => {
    const request = ++latest.current
    const isLatest = () => request === latest.current
    return listVoices().then(
      (list) => {
        if (!isLatest()) return
        setVoices(list)
        setLoadError(null)
      },
      (err: unknown) => {
        if (isLatest()) setLoadError(message(err))
      },
    )
  }, [])

  const downloading = voices?.some((voice) => voice.status === 'downloading') ?? false
  useEffect(() => void load(), [load])
  useEffect(() => {
    const timer = window.setInterval(() => void load(), downloading ? POLL_DOWNLOADING : POLL_QUIET)
    return () => window.clearInterval(timer)
  }, [load, downloading])

  const run = async (action: Action, voice: Voice) => {
    setBusy(voice.id)
    setActionError(null)
    if (action === 'remove' && player.playing?.id === voice.id) player.stop()
    try {
      await act(action, voice.id)
    } catch (err) {
      setActionError({ id: voice.id, message: message(err) })
    }
    await load()
    setBusy(null)
  }

  // No page margins: the system's settings column already places it.
  return (
    <div className="settings">
      <Card>
        <CardHeader
          title="Voices"
          description="They run on this machine, so what they read stays on it. Other packages use them to turn text into speech."
        />
        {loadError && (
          <Banner className="voices-error" title="Couldn't load the voices">
            {loadError}
          </Banner>
        )}
        {!voices && !loadError && (
          <div className="voices-loading" role="status">
            <span className="bx-spinner" aria-hidden />
            Loading…
          </div>
        )}
        {voices && (
          <ul className="voices">
            {voices.map((voice) => (
              <VoiceRow
                key={voice.id}
                voice={voice}
                busy={busy === voice.id}
                disabled={busy !== null}
                actionError={actionError?.id === voice.id ? actionError.message : null}
                onAction={(action) => void run(action, voice)}
                playing={player.playing?.id === voice.id ? player.playing.state : null}
                onPlay={() => {
                  setActionError(null)
                  void player.play(voice)
                }}
                onStop={player.stop}
              />
            ))}
          </ul>
        )}
      </Card>
    </div>
  )
}

type VoiceRowProps = {
  voice: Voice
  busy: boolean
  disabled: boolean
  actionError: string | null
  onAction: (action: Action) => void
  /** Whether its sample is played, or made for that. */
  playing: Playing['state'] | null
  onPlay: () => void
  onStop: () => void
}

function VoiceRow({ voice, busy, disabled, actionError, onAction, playing, onPlay, onStop }: VoiceRowProps) {
  const { name, status, download_size: size, downloaded = 0 } = voice
  const buttonRef = useRef<HTMLButtonElement>(null)
  const button = { ref: buttonRef, size: 'sm', loading: busy, disabled } as const

  // A click disables its button, and another often takes its place: the keyboard's focus, lost
  // with it, goes to the one that's there now. Not when it has moved on, also out of this frame.
  const wasBusy = useRef(false)
  useEffect(() => {
    if (wasBusy.current && !busy && document.hasFocus() && document.activeElement === document.body) {
      buttonRef.current?.focus()
    }
    wasBusy.current = busy
  }, [busy])

  return (
    <li className="voice">
      <div className="voice-row">
        <div className="voice-text">
          <h3 className="voice-name">{name}</h3>
          <p className="voice-description">
            {voice.hint} {formatBytes(size)}, about {formatBytes(voice.memory)} of memory.
          </p>
        </div>
        <div className="voice-actions">
          {status === 'ready' && (
            <>
              <Pill tone="green" dot>
                Ready
              </Pill>
              {playing ? (
                <Button
                  size="sm"
                  icon={playing === 'loading' && <span className="bx-spinner" aria-hidden />}
                  aria-label={`Stop ${name}`}
                  onClick={onStop}
                >
                  Stop
                </Button>
              ) : (
                <Button size="sm" disabled={disabled} aria-label={`Play ${name}`} title={voice.sample} onClick={onPlay}>
                  Play
                </Button>
              )}
              <Button {...button} variant="soft-danger" aria-label={`Remove ${name}`} onClick={() => onAction('remove')}>
                Remove
              </Button>
            </>
          )}
          {status === 'downloading' && (
            <>
              <Pill tone="blue" dot>
                Downloading
              </Pill>
              <Button {...button} aria-label={`Cancel downloading ${name}`} onClick={() => onAction('cancel')}>
                Cancel
              </Button>
            </>
          )}
          {status === 'absent' && (
            <Button {...button} aria-label={`Download ${name}`} onClick={() => onAction('download')}>
              Download
            </Button>
          )}
        </div>
      </div>
      {status === 'downloading' && (
        <div className="voice-progress">
          <progress value={downloaded} max={size} aria-label={`Downloading ${name}`} />
          <span>
            {formatBytes(downloaded)} of {formatBytes(size)}
          </span>
        </div>
      )}
      {actionError && <Banner title="That didn't work">{actionError}</Banner>}
      {voice.error && <Banner title="The download failed">{voice.error}</Banner>}
    </li>
  )
}
