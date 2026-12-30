import { Button, Card, Container, Input, PageHeader } from '@brxsys/ui-kit'
import { Link } from '@brxsys/ui-kit/icons'
import { useEffect, useState, type FormEvent } from 'react'
import { readHash, writeHash } from './pageHash'
import { Viewer } from './Viewer'

/** The package's own page, where a merge request is opened by its address. */
export function OpenPage() {
  const [{ address, commit }, setPlace] = useState(() => readHash(window.location.hash))
  const [typed, setTyped] = useState(address)

  useEffect(() => {
    const follow = () => {
      const place = readHash(window.location.hash)
      setPlace(place)
      setTyped(place.address)
    }
    window.addEventListener('hashchange', follow)
    return () => window.removeEventListener('hashchange', follow)
  }, [])

  const open = (event: FormEvent) => {
    event.preventDefault()
    window.location.hash = writeHash({ address: typed.trim(), commit: null })
  }
  const showCommit = (picked: string | null) => {
    const place = { address, commit: picked }
    setPlace(place)
    window.location.hash = writeHash(place)
  }

  return (
    <Container className="open-page">
      <PageHeader title="Repos" />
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
          <Viewer key={address} address={address} commit={commit} onCommit={showCommit} />
        </Card>
      )}
    </Container>
  )
}
