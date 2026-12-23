import { Banner, Button, Card, CardHeader, EmptyState, Pill, Table, useToast } from '@brxsys/ui-kit'
import { KeyRound, Plus } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useState } from 'react'
import { api, errorMessage, type Entry, type TemporaryEntry } from './api'
import { EntryDetails } from './EntryDetails'
import { EntryForm } from './EntryForm'
import { Temporary } from './Temporary'

const REFRESH_EVERY = 30_000

type View = { kind: 'list' } | { kind: 'entry'; id: string } | { kind: 'edit'; id: string | null }

/** The vault has only a settings page (`/settings`), which the system shows in its settings: the
 * entries, an entry, or the form for one. */
export default function App() {
  const [entries, setEntries] = useState<Entry[] | null>(null)
  const [temporary, setTemporary] = useState<TemporaryEntry[]>([])
  const [now, setNow] = useState(() => Date.now())
  const [error, setError] = useState<string | null>(null)
  const [view, setView] = useState<View>({ kind: 'list' })
  const toast = useToast()

  const load = useCallback(
    () =>
      Promise.all([api<Entry[]>('entries'), api<TemporaryEntry[]>('temporary')]).then(
        ([entries, temporary]) => {
          setEntries(entries)
          setTemporary(temporary)
          setNow(Date.now())
          setError(null)
        },
        (err: unknown) => setError(errorMessage(err)),
      ),
    [],
  )
  useEffect(() => void load(), [load])

  // Temporary entries come and go while the page is open: an agent makes them, and they expire.
  useEffect(() => {
    const timer = window.setInterval(() => {
      setNow(Date.now())
      // One that fails is made up for by the next.
      api<TemporaryEntry[]>('temporary').then(setTemporary, () => {})
    }, REFRESH_EVERY)
    return () => window.clearInterval(timer)
  }, [])

  const current = temporary.filter((entry) => new Date(entry.expires_at).getTime() > now)
  const entry = view.kind !== 'list' && view.id ? entries?.find((entry) => entry.id === view.id) : undefined
  const list = () => setView({ kind: 'list' })

  // No page margins: the system's settings column already places it.
  return (
    <div className="settings">
      {view.kind === 'edit' ? (
        <EntryForm
          entry={entry}
          onCancel={() => setView(entry ? { kind: 'entry', id: entry.id } : { kind: 'list' })}
          onSaved={(saved) => {
            void load()
            setView({ kind: 'entry', id: saved.id })
          }}
        />
      ) : view.kind === 'entry' && entry ? (
        <EntryDetails
          entry={entry}
          onBack={list}
          onEdit={() => setView({ kind: 'edit', id: entry.id })}
          onDeleted={() => {
            void load()
            list()
          }}
        />
      ) : (
        <>
          <Card>
            <CardHeader
              title="Secrets"
              actions={
                <Button
                  size="sm"
                  variant="primary"
                  icon={<Plus />}
                  disabled={!entries}
                  onClick={() => setView({ kind: 'edit', id: null })}
                >
                  New
                </Button>
              }
            />
            {error && <Banner title="Couldn't load the secrets">{error}</Banner>}
            {entries === null && !error && (
              <div className="loading">
                <span className="bx-spinner" aria-label="Loading" />
              </div>
            )}
            {entries?.length === 0 && <EmptyState icon={<KeyRound />} title="No secrets yet" />}
            {entries && entries.length > 0 && (
              <Table className="entry-table">
                <thead>
                  <tr>
                    <th>Name</th>
                    <th>Description</th>
                    <th>Fields</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {entries.map((entry) => (
                    <tr
                      key={entry.id}
                      className={entry.overridden ? 'entry-row entry-row--overridden' : 'entry-row'}
                      onClick={() => setView({ kind: 'entry', id: entry.id })}
                    >
                      <td className="entry-name bx-table-strong bx-mono">{entry.name}</td>
                      <td className="entry-description">{entry.description}</td>
                      <td className="entry-fields">{entry.fields.map((field) => field.name).join(', ')}</td>
                      <td className="entry-scope bx-table-end">
                        <ScopePill entry={entry} />
                      </td>
                    </tr>
                  ))}
                </tbody>
              </Table>
            )}
          </Card>
          {current.length > 0 && (
            <Temporary
              entries={current}
              now={now}
              onKept={(kept) => {
                void load()
                setView({ kind: 'entry', id: kept.id })
              }}
              onDeleted={() => void load()}
              onGone={(entry) => {
                toast({
                  tone: 'blue',
                  message: 'That temporary secret is gone: it expired, or was deleted or kept elsewhere.',
                })
                setTemporary((entries) => entries.filter(({ id }) => id !== entry.id))
                void load()
              }}
            />
          )}
        </>
      )}
    </div>
  )
}

export function ScopePill({ entry }: { entry: Entry }) {
  if (!entry.shared) return <Pill tone="accent">Personal</Pill>
  return <Pill title={entry.overridden ? 'Your personal one is used' : undefined}>Shared</Pill>
}
