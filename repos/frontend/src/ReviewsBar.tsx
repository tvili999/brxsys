import { cx, IconButton, Input } from '@brxsys/ui-kit'
import { Search, X } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import type { Filter } from './reviews'
import { Switch } from './Switch'

const TYPING_MS = 300

export function ReviewsBar({ filter, isLoading, onFilter }: { filter: Filter; isLoading: boolean; onFilter: (filter: Filter) => void }) {
  const { state, search } = filter
  const [typed, setTyped] = useState(search)
  const [known, setKnown] = useState(search)
  const [isOpen, setOpen] = useState(search !== '')
  const field = useRef<HTMLInputElement>(null)
  if (known !== search) {
    setKnown(search)
    if (typed.trim() !== search) setTyped(search)
    if (search) setOpen(true)
  }

  const wanted = typed.trim()
  const latest = useRef(onFilter)
  useEffect(() => {
    latest.current = onFilter
  })
  useEffect(() => {
    if (wanted === search) return
    const typing = setTimeout(() => latest.current({ state, search: wanted }), TYPING_MS)
    return () => clearTimeout(typing)
  }, [wanted, search, state])

  const toggle = () => {
    flushSync(() => {
      setOpen(!isOpen)
      if (isOpen) setTyped('')
    })
    if (!isOpen) field.current?.focus()
  }
  return (
    <div className={cx('reviews-bar', isOpen && 'reviews-bar--searching')}>
      <Switch
        label="Which merge requests"
        value={state}
        options={[
          { value: 'open', label: 'Open' },
          { value: 'merged', label: 'Merged' },
          { value: 'closed', label: 'Closed' },
        ]}
        onChange={(chosen) => onFilter({ state: chosen, search: wanted })}
      />
      {isLoading && <span className="bx-spinner" role="status" aria-label="Loading" />}
      <IconButton className="reviews-search-button" icon={isOpen ? <X /> : <Search />} label={isOpen ? 'Close the search' : 'Search merge requests'} aria-expanded={isOpen} onClick={toggle} />
      <Input
        ref={field}
        shellClassName="reviews-search"
        icon={<Search />}
        type="search"
        enterKeyHint="search"
        autoComplete="off"
        spellCheck={false}
        aria-label="Search merge requests"
        placeholder="Search merge requests"
        value={typed}
        onChange={(event) => setTyped(event.target.value)}
      />
    </div>
  )
}
