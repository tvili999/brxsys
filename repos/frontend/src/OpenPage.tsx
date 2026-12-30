import { Button, Card, Container, PageHeader } from '@brxsys/ui-kit'
import { ArrowLeft } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useLayoutEffect, useMemo, useState } from 'react'
import { AddressForm } from './AddressForm'
import { CommitPage } from './CommitPage'
import { favoritesOf } from './favorites'
import { Home } from './home'
import { browserStorage } from './kept'
import { lastNumbers } from './numbers'
import { OpenProject } from './openProject'
import { goTo, PROJECTS, readHash, stayAt, type Place, type ReviewPlace } from './pageHash'
import { ProjectPage } from './ProjectPage'
import { ProjectsPage } from './ProjectsPage'
import { ReviewPage } from './ReviewPage'
import { session, signedInUser, system, taskSource } from './session'
import { Tasks } from './tasks'
import { Viewer } from './Viewer'

const openHome = () => new Home(system, favoritesOf(session.fetch), () => lastNumbers(browserStorage(), signedInUser()))

const openAddress = (address: string) => goTo({ kind: 'review', address, commit: null, project: null })

/** The package's own page: the favorite projects, one project, or a merge request. */
export function OpenPage() {
  const [place, setPlace] = useState(() => readHash(window.location.hash))
  const [home] = useState(openHome)
  const [tasks] = useState(() => new Tasks(taskSource))
  const projectAddress = place.kind === 'projects' ? null : place.project
  const project = useMemo(() => {
    if (projectAddress === null) return null
    const knownProvider = () => (home.snapshot().isLookingForHosts ? null : (home.hostOf(projectAddress)?.provider ?? null))
    return new OpenProject(system, projectAddress, knownProvider, (addresses) => void tasks.find(addresses))
  }, [projectAddress, home, tasks])

  useEffect(() => {
    const follow = () => setPlace(readHash(window.location.hash))
    window.addEventListener('hashchange', follow)
    return () => window.removeEventListener('hashchange', follow)
  }, [])

  const replacePlace = useCallback((next: Place) => {
    stayAt(next)
    setPlace(next)
  }, [])

  const review = place.kind === 'review' ? place.address : null
  useLayoutEffect(() => {
    if (place.kind !== 'project' && place.kind !== 'graph') window.scrollTo(0, 0)
  }, [place.kind, review])

  if (place.kind === 'projects') return <ProjectsPage home={home} onOpen={openAddress} />
  if (place.kind === 'project' || place.kind === 'graph') return <ProjectPage key={place.project} open={project!} home={home} tasks={tasks} place={place} onPlace={replacePlace} />
  if (place.kind === 'commit') return <CommitPage key={place.commit} open={project!} place={place} />

  const showCommit = (commit: string | null) => {
    const picked: Place = { ...place, commit }
    setPlace(picked)
    goTo(picked)
  }
  if (project) return <ReviewPage key={place.address} project={project} tasks={tasks} address={place.address} commit={place.commit} onCommit={showCommit} />
  return <AddressedReview place={place} onCommit={showCommit} />
}

function AddressedReview({ place: { address, commit }, onCommit }: { place: ReviewPlace; onCommit: (commit: string | null) => void }) {
  return (
    <Container className="open-page">
      <PageHeader
        title="Repos"
        actions={
          <Button size="sm" icon={<ArrowLeft />} onClick={() => goTo(PROJECTS)}>
            Projects
          </Button>
        }
      />
      <AddressForm key={address} address={address} onOpen={openAddress} />
      <Card className="open-card">
        <Viewer key={address} address={address} commit={commit} onCommit={onCommit} fix="Correct it above." titled />
      </Card>
    </Container>
  )
}
