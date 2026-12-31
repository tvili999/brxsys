import { IconButton, Input } from '@brxsys/ui-kit'
import { Search as SearchIcon, X } from '@brxsys/ui-kit/icons'
import { useRef, type KeyboardEvent } from 'react'
import { IGNORED, LITERAL } from '../inputs'
import type { Search } from './useSearch'

export function SearchBox({ search, onLeaveDown }: { search: Search; onLeaveDown: () => void }) {
  const input = useRef<HTMLInputElement>(null)

  const clear = () => {
    search.clear()
    input.current?.focus({ preventScroll: true })
  }

  const actOnKey = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return
    if (event.key === 'Escape' && search.query !== '') clear()
    else if (event.key === 'ArrowDown') onLeaveDown()
    else return
    event.preventDefault()
  }

  return (
    <Input
      ref={input}
      role="searchbox"
      aria-label="Search secrets"
      placeholder="Search by name, description, field or folder"
      icon={<SearchIcon aria-hidden />}
      value={search.query}
      onChange={(event) => search.search(event.target.value)}
      onKeyDown={actOnKey}
      autoComplete="off"
      {...LITERAL}
      {...IGNORED}
      trailing={
        search.query !== '' && (
          <IconButton size="sm" variant="ghost" label="Clear search" icon={<X />} onClick={clear} />
        )
      }
    />
  )
}
