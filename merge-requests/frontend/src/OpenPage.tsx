import { Button, Card, Container, Input, PageHeader } from '@brxsys/ui-kit'
import { Link } from '@brxsys/ui-kit/icons'
import { useEffect, useState, type FormEvent } from 'react'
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
  const [typed, setTyped] = useState(address)

  useEffect(() => {
    const follow = () => {
      setAddress(addressInHash())
      setTyped(addressInHash())
    }
    window.addEventListener('hashchange', follow)
    return () => window.removeEventListener('hashchange', follow)
  }, [])

  const open = (event: FormEvent) => {
    event.preventDefault()
    window.location.hash = encodeURIComponent(typed.trim())
  }

  return (
    <Container className="open-page">
      <PageHeader title="Merge requests" />
      <form className="open-form" onSubmit={open}>
        <Input
          variant="raised"
          icon={<Link />}
          type="text"
          inputMode="url"
          autoComplete="off"
          spellCheck={false}
          aria-label="Address of a merge request"
          placeholder="https://gitlab.example.com/group/project/-/merge_requests/41"
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
        <Button type="submit" variant="primary" disabled={!typed.trim()}>
          Open
        </Button>
      </form>
      {address && (
        <Card className="open-card">
          <Viewer key={address} address={address} />
        </Card>
      )}
    </Container>
  )
}
