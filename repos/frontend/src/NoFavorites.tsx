import { Button, EmptyState } from '@brxsys/ui-kit'
import { FolderGit2, Plus } from '@brxsys/ui-kit/icons'
import type { Known } from './open'

type NoFavoritesProps = { hasHosts: boolean; providers: Known[]; onAdd: () => void }

export function NoFavorites({ hasHosts, providers, onAdd }: NoFavoritesProps) {
  if (hasHosts) {
    return (
      <EmptyState
        className="notice"
        icon={<FolderGit2 />}
        title="Keep the projects you work on here"
        description="See how many merge requests are open in each, from all your git hosts."
        action={
          <Button variant="primary" icon={<Plus />} onClick={onAdd}>
            Add projects
          </Button>
        }
      />
    )
  }
  const settings = providers.filter(({ projects, addresses }) => projects && addresses.length === 0)
  return (
    <EmptyState
      className="notice"
      icon={<FolderGit2 />}
      title="No git host is set up"
      description={
        settings.length > 0
          ? 'Your projects come from your git hosts. Add the address of one in the settings, and they can be listed here.'
          : 'Your projects come from your git hosts. Install a package for yours, such as review-gitlab for GitLab, and add its address in the package’s settings.'
      }
      action={
        <div className="no-host-links">
          {settings.map(({ pkg, name }) => (
            <a key={pkg} className="bx-button bx-button--primary" href={`/settings/packages/${encodeURIComponent(pkg)}`} target="_top">
              Set up {name}
            </a>
          ))}
          {settings.length === 0 && (
            <a className="bx-button bx-button--primary" href="/settings/packages" target="_top">
              Open the packages
            </a>
          )}
        </div>
      }
    />
  )
}
