import { useToast } from '@brxsys/ui-kit'
import { EntryDetails } from './EntryDetails'
import { EntryForm } from './EntryForm'
import { SecretsCard } from './SecretsCard'
import { Temporary } from './Temporary'
import { useVault } from './useVault'

/** The vault's settings page (`/settings`), which the system shows in its settings: the
 * entries, an entry, or the form for one. */
export default function App() {
  const vault = useVault()
  const { view, entry, tree, temporary } = vault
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
          onSaved={(saved) => vault.saved(saved, entry)}
          onFailed={() => void vault.load()}
        />
      ) : view.kind === 'entry' && entry ? (
        <EntryDetails
          entry={entry}
          folderPath={tree.byId.get(entry.folder_id ?? 0)?.path}
          onBack={vault.showList}
          onEdit={() => vault.editEntry(entry.id)}
          onDeleted={() => vault.deleted(entry)}
          onGone={() =>
            void vault.leaveIfGone(entry).then((isGone) => {
              if (isGone) toast({ tone: 'blue', message: `${entry.name} is gone: it was deleted elsewhere.` })
            })
          }
        />
      ) : (
        <>
          <SecretsCard vault={vault} />
          {temporary.length > 0 && (
            <Temporary
              entries={temporary}
              now={vault.now}
              onKept={(kept) => vault.saved(kept, undefined)}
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
