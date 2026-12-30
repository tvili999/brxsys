import { Card, Container, PageHeader } from '@brxsys/ui-kit'
import { useEffect, useState } from 'react'
import { AddressForm } from './AddressForm'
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

/** The package's own page, where a merge request is opened by its address. */
export function OpenPage() {
  const [address, setAddress] = useState(addressInHash)

  useEffect(() => {
    const follow = () => setAddress(addressInHash())
    window.addEventListener('hashchange', follow)
    return () => window.removeEventListener('hashchange', follow)
  }, [])

  const open = (typed: string) => {
    window.location.hash = encodeURIComponent(typed)
  }

  return (
    <Container className="open-page">
      <PageHeader title="Repos" />
      <AddressForm key={address} address={address} onOpen={open} />
      {address && (
        <Card className="open-card">
          <Viewer key={address} address={address} />
        </Card>
      )}
    </Container>
  )
}
