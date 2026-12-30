import { Banner, Button, Card, CardHeader, EmptyState } from '@brxsys/ui-kit'
import { FolderPlus, KeyRound, Plus } from '@brxsys/ui-kit/icons'
import { FolderDialogs } from './folders/FolderDialogs'
import { FolderMenu } from './folders/FolderMenu'
import { SecretTree } from './folders/SecretTree'
import { useSecretsCard } from './useSecretsCard'
import type { Vault } from './useVault'

export function SecretsCard({ vault }: { vault: Vault }) {
  const { entries, tree, error } = vault
  const { treeRef, dialogs, toggle, pick } = useSecretsCard(vault)
  const isEmpty = entries?.length === 0 && tree.folders.length === 0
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
      {entries && !isEmpty && (
        <SecretTree
          ref={treeRef}
          tree={tree}
          isOpen={vault.openFolders.isOpen}
          onToggle={toggle}
          onOpenSecret={(entry) => vault.showEntry(entry.id)}
          folderMenu={(folder) => <FolderMenu name={folder.name} onPick={(action) => pick(action, folder)} />}
        />
      )}
      <FolderDialogs dialogs={dialogs} tree={tree} />
    </Card>
  )
}
