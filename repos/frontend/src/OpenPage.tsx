import { Button, Card, Container, PageHeader } from '@brxsys/ui-kit'
import { ArrowLeft } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'
import { AddressForm } from './AddressForm'
import { favoritesOf } from './favorites'
import { Home } from './home'
import { browserStorage } from './kept'
import { lastNumbers } from './numbers'
import { ProjectsPage } from './ProjectsPage'
import { session, signedInUser, system } from './session'
import { Viewer } from './Viewer'

/** The page's own address has the merge request's after its `#`. */
function addressInHash(): string {
  const hash = window.location.hash.slice(1)
  try {
    return decodeURIComponent(hash)
  } catch {
    return hash
  }
}

const openHome = () => new Home(system, favoritesOf(session.fetch), () => lastNumbers(browserStorage(), signedInUser()))

/** The package's own page: the favorite projects, or the merge request in its address. */
export function OpenPage() {
  const [address, setAddress] = useState(addressInHash)
  const [home] = useState(openHome)

  useEffect(() => {
    const follow = () => setAddress(addressInHash())
    window.addEventListener('hashchange', follow)
    return () => window.removeEventListener('hashchange', follow)
  }, [])

  const open = (typed: string) => {
    window.location.hash = encodeURIComponent(typed)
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
        <Viewer key={address} address={address} />
      </Card>
    </Container>
  )
}
