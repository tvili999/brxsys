import { Button, cx, IconButton, Input, Select } from '@brxsys/ui-kit'
import { ChevronDown, ChevronUp, GitBranch, Search, X } from '@brxsys/ui-kit/icons'
import { useRef, useState, type KeyboardEvent } from 'react'
import { flushSync } from 'react-dom'
import type { Graph, GraphState } from './graph'

const ALL = ''

type GraphBarProps = { graph: Graph; state: GraphState; branch: string | null; onBranch: (branch: string | null) => void }

export function GraphBar({ graph, state, branch, onBranch }: GraphBarProps) {
  const { refs, search, step, rows } = state
  const [isOpen, setOpen] = useState(search.text !== '')
  const field = useRef<HTMLInputElement>(null)
  const branches = refs?.all.filter(({ kind }) => kind === 'branch').map(({ name }) => name) ?? []

  const toggle = () => {
    flushSync(() => {
      setOpen(!isOpen)
      if (isOpen) graph.searchFor('')
    })
    if (!isOpen) field.current?.focus()
  }
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === 'Enter') graph.stepToMatch(event.shiftKey ? -1 : 1)
    if (event.key !== 'Escape' || !search.text) return
    event.preventDefault()
    graph.searchFor('')
  }
  return (
    <>
      <div className={cx('reviews-bar', 'graph-bar', isOpen && 'reviews-bar--searching')}>
        <div className="graph-branch">
          <GitBranch aria-hidden />
          <Select aria-label="Which branches" value={branch ?? ALL} onChange={(event) => onBranch(event.target.value === ALL ? null : event.target.value)}>
            <option value={ALL}>All branches</option>
            {branch !== null && !branches.includes(branch) && <option>{branch}</option>}
            {branches.map((name) => (
              <option key={name}>{name}</option>
            ))}
          </Select>
        </div>
        {step === 'loading' && rows && <span className="bx-spinner" role="status" aria-label="Loading" />}
        <IconButton className="reviews-search-button" icon={isOpen ? <X /> : <Search />} label={isOpen ? 'Close the search' : 'Search commits'} aria-expanded={isOpen} onClick={toggle} />
        <Input
          ref={field}
          shellClassName="reviews-search"
          icon={<Search />}
          type="search"
          enterKeyHint="search"
          autoComplete="off"
          spellCheck={false}
          aria-label="Search commits"
          placeholder="Search commits"
          value={search.text}
          onChange={(event) => graph.searchFor(event.target.value)}
          onKeyDown={onKeyDown}
        />
      </div>
      {search.text.trim() !== '' && rows && <Found graph={graph} state={state} />}
    </>
  )
}

function Found({ graph, state: { search, rows, next, step } }: { graph: Graph; state: GraphState }) {
  const { matches, current } = search
  const loaded = `${rows!.length} loaded ${rows!.length === 1 ? 'commit' : 'commits'}`
  const found = matches.length === 0 ? 'Nothing found' : `${matches.indexOf(current ?? '') + 1} of ${matches.length}`
  return (
    <div className="graph-found">
      <span role="status">
        <strong>{found}</strong> in {next === null ? `all ${rows!.length} commits` : loaded}
      </span>
      <span className="graph-found-steps">
        <IconButton variant="ghost" size="sm" icon={<ChevronUp />} label="Previous match" disabled={matches.length === 0} onClick={() => graph.stepToMatch(-1)} />
        <IconButton variant="ghost" size="sm" icon={<ChevronDown />} label="Next match" disabled={matches.length === 0} onClick={() => graph.stepToMatch(1)} />
      </span>
      {next !== null && (
        <Button size="sm" loading={step === 'adding'} onClick={() => void graph.addMore()}>
          Load more
        </Button>
      )}
    </div>
  )
}
