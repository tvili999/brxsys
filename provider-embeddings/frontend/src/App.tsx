import { Banner, Button, Card, CardHeader, formatBytes, Pill } from '@brxsys/ui-kit'
import { useCallback, useEffect, useRef, useState } from 'react'
import { act, listModels, type Action, type Model } from './api'

/** How often the list is read again, in ms: a download's progress, and what changed elsewhere. */
const POLL_DOWNLOADING = 1000
const POLL_QUIET = 10_000

const message = (err: unknown) => (err instanceof Error ? err.message : String(err))

/** The package has only a settings page (`/settings`), which the system shows in its settings: the
 * embedding models, to download and remove. Downloads run in the backend, so they go on without it. */
export default function App() {
  const [models, setModels] = useState<Model[] | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [actionError, setActionError] = useState<string | null>(null)
  /** The model a click is being carried out on. */
  const [busy, setBusy] = useState<string | null>(null)
  // An answer that comes after a newer one is old news.
  const latest = useRef(0)

  const load = useCallback(() => {
    const request = ++latest.current
    const isLatest = () => request === latest.current
    return listModels().then(
      (list) => {
        if (!isLatest()) return
        setModels(list)
        setLoadError(null)
      },
      (err: unknown) => {
        if (isLatest()) setLoadError(message(err))
      },
    )
  }, [])

  const downloading = models?.some((model) => model.status === 'downloading') ?? false
  useEffect(() => void load(), [load])
  useEffect(() => {
    const timer = window.setInterval(() => void load(), downloading ? POLL_DOWNLOADING : POLL_QUIET)
    return () => window.clearInterval(timer)
  }, [load, downloading])

  const run = async (action: Action, model: Model) => {
    setBusy(model.id)
    setActionError(null)
    try {
      await act(action, model.id)
    } catch (err) {
      setActionError(message(err))
    }
    await load()
    setBusy(null)
  }

  const error = actionError ?? loadError
  // No page margins: the system's settings column already places it.
  return (
    <div className="settings">
      <Card>
        <CardHeader
          title="Embedding models"
          description="They run on this machine. Other packages, such as the wiki, use them to search by meaning."
        />
        {error && (
          <Banner className="models-error" title={actionError ? "That didn't work" : "Couldn't load the models"}>
            {error}
          </Banner>
        )}
        {models && (
          <ul className="models">
            {models.map((model) => (
              <ModelRow
                key={model.id}
                model={model}
                busy={busy === model.id}
                disabled={busy !== null}
                onAction={(action) => void run(action, model)}
              />
            ))}
          </ul>
        )}
      </Card>
    </div>
  )
}

type ModelRowProps = {
  model: Model
  busy: boolean
  disabled: boolean
  onAction: (action: Action) => void
}

function ModelRow({ model, busy, disabled, onAction }: ModelRowProps) {
  const { name, status, download_size: size, downloaded = 0 } = model
  const button = { size: 'sm', loading: busy, disabled } as const
  return (
    <li className="model">
      <div className="model-row">
        <div className="model-text">
          <h3 className="model-name">{name}</h3>
          <p className="model-description">
            {model.hint} {formatBytes(size)}, about {formatBytes(model.memory)} of memory.
          </p>
        </div>
        <div className="model-actions">
          {status === 'ready' && (
            <>
              <Pill tone="green" dot>
                Ready
              </Pill>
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
        <div className="model-progress">
          <progress value={downloaded} max={size} aria-label={`Downloading ${name}`} />
          <span>
            {formatBytes(downloaded)} of {formatBytes(size)}
          </span>
        </div>
      )}
      {model.error && <Banner title="The download failed">{model.error}</Banner>}
    </li>
  )
}
