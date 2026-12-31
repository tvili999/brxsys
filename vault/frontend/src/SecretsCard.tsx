import { Banner, Button, Card, CardHeader, EmptyState } from '@brxsys/ui-kit'
import { FolderPlus, KeyRound, Plus, SearchX } from '@brxsys/ui-kit/icons'
import { FolderDialogs } from './folders/FolderDialogs'
import { FolderMenu } from './folders/FolderMenu'
import { MoveSecretsDialog } from './folders/MoveSecretsDialog'
import { SearchBox } from './folders/SearchBox'
import { SecretTree } from './folders/SecretTree'
import { SelectionBar } from './folders/SelectionBar'
import { TopLevelDrop } from './folders/TopLevelDrop'
import { useSecretsCard } from './useSecretsCard'
import type { Vault } from './useVault'

export function SecretsCard({ vault }: { vault: Vault }) {
  const { entries, tree, search, selection, error } = vault
  const { treeRef, dialogs, move, drag, isOpen, toggle, pick, clearSelection, focusFirstRow } = useSecretsCard(vault)
  const isEmpty = entries?.length === 0 && tree.folders.length === 0
  const nothingFound = search.isActive && search.results.entries.length + search.results.folders.length === 0
  return (
    <Card className="secrets-card">
      <CardHeader
        title="Secrets"
        actions={
          <div className="entry-actions">
            <Button
              size="sm"
              icon={<FolderPlus />}
              disabled={!entries}
              onClick={() => dialogs.ask({ kind: 'create', parent: null })}
            >
              New folder
            </Button>
            <Button
              size="sm"
              variant="primary"
              icon={<Plus />}
              disabled={!entries}
              onClick={() => vault.newEntry(null)}
            >
              New
            </Button>
          </div>
        }
      />
      {error && <Banner title="Couldn't load the secrets">{error}</Banner>}
      {entries === null && !error && (
        <div className="loading">
          <span className="bx-spinner" aria-label="Loading" />
        </div>
      )}
      {isEmpty && <EmptyState icon={<KeyRound />} title="No secrets yet" />}
      {entries && !isEmpty && <SearchBox search={search} onLeaveDown={focusFirstRow} />}
      {entries && nothingFound && <EmptyState role="status" icon={<SearchX />} title="No secret matches the search" />}
      {entries && !isEmpty && !nothingFound && (
        <SecretTree
          ref={treeRef}
          tree={search.results}
          isOpen={isOpen}
          onToggle={toggle}
          onOpenSecret={(entry) => vault.showEntry(entry.id)}
          isSelected={selection.has}
          onSelect={selection.toggle}
          drag={drag}
          folderMenu={(folder) => <FolderMenu name={folder.name} onPick={(action) => pick(action, folder)} />}
        />
      )}
      {drag.canDropOnTop ? (
        <TopLevelDrop drag={drag} />
      ) : (
        selection.selected.length > 0 && (
          <SelectionBar count={selection.selected.length} onMove={move.ask} onClear={clearSelection} />
        )
      )}
      <MoveSecretsDialog move={move} tree={tree} />
      <FolderDialogs dialogs={dialogs} tree={tree} />
    </Card>
  )
}
