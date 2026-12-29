import { Button, Input } from '@brxsys/ui-kit'
import { ExternalLink } from '@brxsys/ui-kit/icons'
import { useId, useState } from 'react'
import { newTokenPage } from './accounts'
import { api, ApiError, type Server } from './api'
import { announceConnected } from './connected'
import { onEscape } from './onEscape'
import { useAction } from './useAction'

/** Pasting a token for a server, which is checked before it's kept. */
export function ConnectForm({
  server,
  onConnected,
  onMoved,
  onCancel,
}: {
  server: Server
  onConnected: () => void
  /** The server isn't what's shown any more: its address changed, or it's gone. */
  onMoved: () => void
  /** For a form that the user opened, which takes the focus then. */
  onCancel?: () => void
}) {
  const [token, setToken] = useState('')
  const { busy, error, run, clear } = useAction()
  const id = useId()

  const connect = () =>
    run(async () => {
      try {
        await api.connect(server, token.trim())
      } catch (err) {
        if (err instanceof ApiError && (err.status === 409 || err.status === 404)) {
          setToken('')
          onMoved()
        }
        throw err
      }
      setToken('')
      announceConnected(server.id)
      onConnected()
    })

  return (
    <form
      className="connect-form"
      onKeyDown={onCancel && !busy ? onEscape(onCancel) : undefined}
      onSubmit={(event) => {
        event.preventDefault()
        void connect()
      }}
    >
      <label className="connect-label" htmlFor={id}>
        Personal access token
      </label>
      <Input
        id={id}
        type="password"
        autoFocus={onCancel !== undefined}
        mono
        autoComplete="off"
        placeholder="glpat-…"
        aria-describedby={`${id}-hint`}
        value={token}
        invalid={error !== null}
        readOnly={busy}
        onChange={(event) => {
          setToken(event.target.value)
          clear()
        }}
      />
      {error && (
        <p className="connect-error" role="alert">
          {error}
        </p>
      )}
      <div className="connect-hint" id={`${id}-hint`}>
        <p>
          Needs the api scope.{' '}
          <a href={newTokenPage(server.address)} target="_blank" rel="noreferrer">
            Create one in GitLab
            <ExternalLink aria-hidden />
          </a>
        </p>
        <p>
          It’s sent only to <strong className="address">{server.address}</strong>
        </p>
      </div>
      <div className="form-actions">
        {onCancel && (
          <Button variant="ghost" onClick={onCancel} disabled={busy}>
            Cancel
          </Button>
        )}
        <Button type="submit" variant="primary" loading={busy} disabled={busy || !token.trim()}>
          Connect
        </Button>
      </div>
    </form>
  )
}
