import { Banner, Button, Card, CardHeader, EmptyState, Table, useToast } from '@brxsys/ui-kit'
import { KeyRound, Plus } from '@brxsys/ui-kit/icons'
import { EntryDetails } from './EntryDetails'
import { EntryForm } from './EntryForm'
import { ScopePill } from './ScopePill'
import { Temporary } from './Temporary'
import { useVault } from './useVault'

/** The vault's settings page (`/settings`), which the system shows in its settings: the
 * entries, an entry, or the form for one. */
export default function App() {
  const vault = useVault()
  const { entries, error, view, entry, tree, temporary } = vault
  const toast = useToast()

  // No page margins: the system's settings column already places it.
  return (
    <div className="settings">
      {view.kind === 'edit' ? (
        <EntryForm
          entry={entry}
          tree={tree}
          initialFolder={view.folder}
          onCancel={() => (entry ? vault.showEntry(entry.id) : vault.showList())}
          onSaved={(saved) => vault.saved(saved)}
          onFailed={() => void vault.load()}
        />
      ) : view.kind === 'entry' && entry ? (
        <EntryDetails
          entry={entry}
          folderPath={tree.byId.get(entry.folder_id ?? 0)?.path}
          onBack={vault.showList}
          onEdit={() => vault.editEntry(entry.id)}
          onDeleted={() => vault.deleted(entry)}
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
                  onClick={() => vault.newEntry(null)}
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
                      onClick={() => vault.showEntry(entry.id)}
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
          {temporary.length > 0 && (
            <Temporary
              entries={temporary}
              now={vault.now}
              onKept={(kept) => vault.saved(kept)}
              onDeleted={() => void vault.load()}
              onGone={(entry) => {
                toast({
                  tone: 'blue',
                  message: 'That temporary secret is gone: it expired, or was deleted or kept elsewhere.',
                })
                vault.temporaryGone(entry)
              }}
            />
          )}
        </>
      )}
    </div>
  )
}
