import { Banner, Card, Container, PageHeader } from '@brxsys/ui-kit'
import { useEffect, useSyncExternalStore } from 'react'
import { AddressForm } from './AddressForm'
import type { Home } from './home'
import { Loading, Notice } from './Notice'
import { ProjectCard } from './ProjectCard'
import { ASK_AGAIN_MS, useWhileVisible } from './useWhileVisible'

export function ProjectsPage({ home, onOpen }: { home: Home; onOpen: (address: string) => void }) {
  const state = useSyncExternalStore(home.subscribe, home.snapshot)
  const { favorites, problem, removed, isUnsaved } = state

  useEffect(() => home.open(), [home])
  useWhileVisible(ASK_AGAIN_MS, () => home.lookAgain())

  const cards = [...(favorites ?? []), ...removed].sort((a, b) => a.addedAt - b.addedAt)

  return (
    <Container className="open-page projects-page">
      <Card className="projects">
        <PageHeader title="Projects" className="projects-head" />
        {isUnsaved && <Banner title="Your last change wasn’t saved">These are the projects that are kept. Try it again.</Banner>}
        {!favorites && !problem && <Loading what="Loading your projects" />}
        {!favorites && problem === 'signed-out' && <Notice title="Nobody is signed in" what="Open this page in brxsys, where you’re signed in." />}
        {!favorites && problem === 'unanswered' && <Notice title="Your projects didn’t load" what="The Repos package doesn’t answer." onRetry={() => home.retry()} />}
        {cards.length > 0 && (
          <ul className="project-cards" aria-label="Your projects">
            {cards.map((favorite) => (
              <ProjectCard
                key={favorite.address}
                favorite={favorite}
                state={state}
                host={home.hostOf(favorite.address)}
                isRemoved={removed.includes(favorite)}
                onToggle={() => home.toggle(favorite)}
              />
            ))}
          </ul>
        )}
        <AddressForm address="" onOpen={onOpen} />
      </Card>
    </Container>
  )
}
