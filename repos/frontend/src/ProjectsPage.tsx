import { Banner, Button, Card, Container, PageHeader } from '@brxsys/ui-kit'
import { Plus } from '@brxsys/ui-kit/icons'
import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { AddressForm } from './AddressForm'
import { AddProjects, type Connecting } from './AddProjects'
import type { Home } from './home'
import { hostsOf } from './hosts'
import { HostTroubles } from './HostTroubles'
import { NoFavorites } from './NoFavorites'
import { Loading, Notice } from './Notice'
import { ProjectCard } from './ProjectCard'
import { ASK_AGAIN_MS, useWhileVisible } from './useWhileVisible'

export function ProjectsPage({ home, onOpen }: { home: Home; onOpen: (address: string) => void }) {
  const state = useSyncExternalStore(home.subscribe, home.snapshot)
  const { favorites, problem, removed, isUnsaved, providers, isLookingForHosts } = state
  const hosts = useMemo(() => hostsOf(providers), [providers])
  const [isAdding, setAdding] = useState(false)
  const [connecting, setConnecting] = useState<Connecting | null>(null)
  const add = useRef<HTMLButtonElement>(null)

  useEffect(() => home.open(), [home])
  useWhileVisible(ASK_AGAIN_MS, () => home.lookAgain())

  const cards = [...(favorites ?? []), ...removed].sort((a, b) => a.addedAt - b.addedAt)
  const isEmpty = favorites !== null && cards.length === 0
  const startAdding = () => {
    void home.findHosts()
    setAdding(true)
  }
  const connect = (host: Connecting) => {
    setConnecting(host)
    setAdding(true)
  }
  const stopAdding = () => {
    setAdding(false)
    setConnecting(null)
  }

  return (
    <Container className="open-page projects-page">
      <Card className="projects">
        <PageHeader
          title="Projects"
          className="projects-head"
          actions={
            favorites && hosts.length > 0 && (
              <Button ref={add} variant="primary" icon={<Plus />} aria-label="Add projects" onClick={startAdding}>
                <span>
                  Add<span className="projects-wide"> projects</span>
                </span>
              </Button>
            )
          }
        />
        {isUnsaved && <Banner title="Your last change wasn’t saved">These are the projects that are kept. Try it again.</Banner>}
        {favorites && <HostTroubles state={state} hosts={hosts} onRetry={(host) => home.retryHost(host)} onLookAgain={() => home.retry()} onConnect={connect} />}
        {!favorites && !problem && <Loading what="Loading your projects" />}
        {!favorites && problem === 'signed-out' && <Notice title="Nobody is signed in" what="Open this page in brxsys, where you’re signed in." />}
        {!favorites && problem === 'unanswered' && <Notice title="Your projects didn’t load" what="The Repos package doesn’t answer." onRetry={() => home.retry()} />}
        {isEmpty && (hosts.length > 0 || !isLookingForHosts ? <NoFavorites hasHosts={hosts.length > 0} providers={providers} onAdd={startAdding} /> : <Loading what="Looking for your git hosts" />)}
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
                onFocusLost={() => add.current?.focus()}
              />
            ))}
          </ul>
        )}
        <AddressForm address="" onOpen={onOpen} />
      </Card>
      <AddProjects open={isAdding} home={home} hosts={hosts} connecting={connecting} onConnect={setConnecting} onClose={stopAdding} />
    </Container>
  )
}
