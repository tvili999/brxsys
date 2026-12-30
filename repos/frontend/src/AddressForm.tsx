import { Button, Input } from '@brxsys/ui-kit'
import { Link } from '@brxsys/ui-kit/icons'
import { useState, type FormEvent } from 'react'

export function AddressForm({ address, onOpen }: { address: string; onOpen: (address: string) => void }) {
  const [typed, setTyped] = useState(address)

  const open = (event: FormEvent) => {
    event.preventDefault()
    if (typed.trim()) onOpen(typed.trim())
  }

  return (
    <form className="open-form" onSubmit={open}>
      <Input
        icon={<Link />}
        variant={address ? 'raised' : 'filled'}
        type="text"
        inputMode="url"
        enterKeyHint="go"
        autoComplete="off"
        spellCheck={false}
        aria-label="Address of a merge request"
        placeholder="Open a merge request by its address"
        value={typed}
        onChange={(event) => setTyped(event.target.value)}
      />
      <Button type="submit" variant={address ? 'primary' : 'soft'} disabled={!typed.trim()}>
        Open
      </Button>
    </form>
  )
}
