import { Avatar, Banner, Card, Container } from '@brxsys/ui-kit'
import { ArrowLeft, GitGraph, GitPullRequest } from '@brxsys/ui-kit/icons'
import { useEffect, useSyncExternalStore } from 'react'
import { Crumbs } from './Crumbs'
import type { Home } from './home'
import { HostLink } from './HostLink'
import { Loading, Notice, ProblemNotice } from './Notice'
import { shortAddress } from './open'
import type { OpenProject } from './openProject'
import { PROJECTS, type GraphPlace, type Place, type ProjectPlace } from './pageHash'
import { PlaceLink } from './PlaceLink'
import { ProjectGraph } from './ProjectGraph'
import { ProjectReviews } from './ProjectReviews'
import { nameOf } from './projects'
import { EVERY_OPEN_ONE } from './reviews'
import { StarButton } from './StarButton'
import type { Tasks } from './tasks'
import { ASK_AGAIN_MS, useWhileVisible } from './useWhileVisible'

type ProjectPageProps = { open: OpenProject; home: Home; tasks: Tasks; place: ProjectPlace | GraphPlace; onPlace: (place: Place) => void }

export function ProjectPage({ open, home, tasks, place, onPlace }: ProjectPageProps) {
  const { provider, problem, project, list, graph, commits } = useSyncExternalStore(open.subscribe, open.snapshot)
  const { favorites, isUnsaved } = useSyncExternalStore(home.subscribe, home.snapshot)
  const { address } = open
  const view = place.kind === 'graph' ? 'graph' : 'reviews'

  useEffect(() => open.open(), [open])
  useEffect(() => void home.refresh(), [home])
  useWhileVisible(ASK_AGAIN_MS, () => Promise.all([open.lookAgain(view), home.refresh()]))
  useEffect(() => {
    if (!project || !favorites) return
    home.meet(address, project)
    if (project.address !== address) onPlace({ ...place, project: project.address })
  }, [home, address, project, favorites, place, onPlace])

  const favorite = favorites?.find((one) => one.address === address || one.address === project?.address)
  const known = project ?? favorite
  const name = known?.name ?? nameOf(address)
  const filter = place.kind === 'project' ? place.filter : (list?.snapshot().filter ?? EVERY_OPEN_ONE)
  const toReviews: Place = { kind: 'project', project: address, filter }
  const toGraph: Place = { kind: 'graph', project: address, branch: place.kind === 'graph' ? place.branch : (graph?.snapshot().branch ?? null) }
  return (
    <Container className="open-page projects-page">
      <Card className="projects project-page">
        <header className="project-head">
          <Crumbs above={[{ label: 'Projects', to: PROJECTS }]} here={name} />
          <div className="project-headline">
            <PlaceLink className="project-back" to={PROJECTS} aria-label="Back to Projects">
              <ArrowLeft aria-hidden />
            </PlaceLink>
            <Avatar name={name} size={34} aria-hidden />
            <h1 className="project-heading" title={address}>
              {name}
            </h1>
            {favorites && known && <StarButton isOn={favorite !== undefined} name={name} onToggle={() => home.toggle(favorite ?? known)} />}
            {provider && <HostLink href={project?.address ?? address} name={provider.name || provider.pkg} />}
          </div>
          <nav className="views" aria-label="Views">
            <PlaceLink className="view" to={toReviews} aria-current={view === 'reviews' ? 'page' : undefined}>
              <span className="view-icon">
                <GitPullRequest aria-hidden />
              </span>
              Merge requests
              {project?.openReviews != null && (
                <span className="view-count" title="Open merge requests">
                  {project.openReviews}
                </span>
              )}
            </PlaceLink>
            {(graph || view === 'graph') && (
              <PlaceLink className="view" to={toGraph} aria-current={view === 'graph' ? 'page' : undefined}>
                <span className="view-icon">
                  <GitGraph aria-hidden />
                </span>
                Graph
              </PlaceLink>
            )}
          </nav>
        </header>
        {isUnsaved && <Banner title="Your last change wasn’t saved">The star shows what’s kept. Try it again.</Banner>}
        {!provider && !problem && <Loading what="Looking for the project’s git host" />}
        {problem?.kind === 'not-an-address' && (
          <Notice title="This isn’t an address" what={`“${shortAddress(address)}” should be the whole address of a project, such as https://gitlab.example.com/group/project.`} />
        )}
        {problem && problem.kind !== 'not-an-address' && <ProblemNotice problem={problem} address={address} fix="" onRetry={() => open.retry()} />}
        {provider && view === 'reviews' && !list && <Notice title="No merge requests here" what={`${provider.name || provider.pkg} can’t list a project’s merge requests.`} />}
        {provider && view === 'reviews' && list && (
          <ProjectReviews
            project={open}
            list={list}
            provider={provider}
            tasks={tasks}
            filter={filter}
            onFilter={(chosen) => onPlace({ kind: 'project', project: address, filter: chosen })}
          />
        )}
        {provider && view === 'graph' && !graph && <Notice title="No graph here" what={`${provider.name || provider.pkg} can’t give a project’s commits.`} />}
        {provider && place.kind === 'graph' && graph && commits && (
          <ProjectGraph
            project={open}
            graph={graph}
            commits={commits}
            provider={provider}
            branch={place.branch}
            onBranch={(branch) => onPlace({ kind: 'graph', project: address, branch })}
          />
        )}
      </Card>
    </Container>
  )
}
