import { Avatar, Button, cx } from '@brxsys/ui-kit'
import { Star } from '@brxsys/ui-kit/icons'
import { useId } from 'react'
import { hostName } from './hosts'
import type { HostProjects } from './picker'
import type { Project } from './projects'

type HostSectionProps = {
  own: HostProjects
  search: string
  chosen: ReadonlySet<string>
  onToggle: (project: Project) => void
  onRetry: () => void
  onConnect: (page: string) => void
}

export function HostSection({ own, search, chosen, onToggle, onRetry, onConnect }: HostSectionProps) {
  const { host, isLoading, projects, more, trouble } = own
  const heading = useId()
  return (
    <section className="picker-host" aria-labelledby={heading} aria-busy={isLoading}>
      <h3 id={heading} className="picker-host-name">
        {hostName(host.address)}
        {isLoading && <span className="bx-spinner" role="status" aria-label="Loading" />}
      </h3>
      {trouble?.kind === 'connect' && (
        <div className="picker-says">
          <span>Connect your account to see its projects</span>
          <Button size="sm" className="picker-connect" onClick={() => onConnect(trouble.page)}>
            Connect
          </Button>
        </div>
      )}
      {trouble && trouble.kind !== 'connect' && (
        <div className="picker-says" role="alert">
          <span>{trouble.said || 'Its projects didn’t load.'}</span>
          <Button size="sm" loading={isLoading} onClick={onRetry}>
            Try again
          </Button>
        </div>
      )}
      {projects?.length === 0 && !isLoading && <p className="picker-note">{search ? `Nothing here fits “${search}”` : 'You’re in no projects here'}</p>}
      {projects && projects.length > 0 && (
        <ul className={cx('picker-projects', isLoading && 'picker-projects--old')}>
          {projects.map((project) => (
            <li key={project.address}>
              <button type="button" className="picker-project" aria-pressed={chosen.has(project.address)} onClick={() => onToggle(project)}>
                <Avatar name={project.name} size={32} aria-hidden />
                <span className="picker-project-text">
                  <span className="picker-project-name">{project.name}</span>
                  <span className="picker-project-group">{project.group}</span>
                </span>
                <Star className="picker-star" aria-hidden />
              </button>
            </li>
          ))}
        </ul>
      )}
      {more && <p className="picker-note">There are more. Search for the one you’re looking for.</p>}
    </section>
  )
}
