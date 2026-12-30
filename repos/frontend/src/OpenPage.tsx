import { Button, Card, Container, PageHeader } from '@brxsys/ui-kit'
import { ArrowLeft } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'
import { AddressForm } from './AddressForm'
import { favoritesOf } from './favorites'
import { Home } from './home'
import { browserStorage } from './kept'
import { lastNumbers } from './numbers'
import { readHash, writeHash } from './pageHash'
import { ProjectsPage } from './ProjectsPage'
import { session, signedInUser, system } from './session'
import { Viewer } from './Viewer'

const openHome = () => new Home(system, favoritesOf(session.fetch), () => lastNumbers(browserStorage(), signedInUser()))

/** The package's own page: the favorite projects, or the merge request in its address. */
export function OpenPage() {
  const [{ address, commit }, setPlace] = useState(() => readHash(window.location.hash))
  const [home] = useState(openHome)

  useEffect(() => {
    const follow = () => setPlace(readHash(window.location.hash))
    window.addEventListener('hashchange', follow)
    return () => window.removeEventListener('hashchange', follow)
  }, [])

  const open = (typed: string) => {
    window.location.hash = writeHash({ address: typed, commit: null })
  }
  const showCommit = (picked: string | null) => {
    const place = { address, commit: picked }
    setPlace(place)
    window.location.hash = writeHash(place)
  }

  if (!address) return <ProjectsPage home={home} onOpen={open} />
  return (
    <Container className="open-page">
      <PageHeader
        title="Repos"
        actions={
          <Button size="sm" icon={<ArrowLeft />} onClick={() => open('')}>
            Projects
          </Button>
        }
      />
      <AddressForm key={address} address={address} onOpen={open} />
      <Card className="open-card">
        <Viewer key={address} address={address} commit={commit} onCommit={showCommit} />
      </Card>
    </Container>
  )
}
