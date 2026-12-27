import { cx, useBackToClose } from '@brxsys/ui-kit'
import { CornerDownLeft, FileText, Search } from '@brxsys/ui-kit/icons'
import { useEffect, useId, useRef, useState } from 'react'
import { api, type Found, type Hit } from './api'
import { headingOf } from './links'

/** How long after the last key the search starts, in ms. */
const TYPING_MS = 120

type Props = {
  open: boolean
  onClose: () => void
  onPick: (page: number, heading: string | null) => void
}

/** The window over the page that searches while typing. */
export function SearchWindow({ open, onClose, onPick }: Props) {
  const ref = useRef<HTMLDialogElement>(null)
  useBackToClose(open, onClose)

  useEffect(() => {
    const dialog = ref.current
    if (!dialog) return
    if (open && !dialog.open) dialog.showModal()
    if (!open && dialog.open) dialog.close()
  }, [open])

  return (
    <dialog
      ref={ref}
      className="bx-modal wk-search"
      aria-label="Search"
      onCancel={(event) => {
        event.preventDefault()
        onClose()
      }}
      onClick={(event) => {
        if (event.target === event.currentTarget) onClose()
      }}
    >
      {open && <SearchBody onClose={onClose} onPick={onPick} />}
    </dialog>
  )
}

/** What was found, and for which query. */
type Answer = { query: string; found: Found | null; error: string | null }

function SearchBody({ onClose, onPick }: Omit<Props, 'open'>) {
  const [text, setText] = useState('')
  const [answer, setAnswer] = useState<Answer | null>(null)
  const [active, setActive] = useState(0)
  /** Enter was pressed before the results were there. */
  const goOn = useRef(false)
  const input = useRef<HTMLInputElement>(null)
  const list = useId()
  const query = text.trim()

  const pick = (hit: Hit) => onPick(hit.page_id, headingOf(hit.link))
  const latestPick = useRef(pick)
  latestPick.current = pick

  useEffect(() => input.current?.focus(), [])

  useEffect(() => {
    goOn.current = false
    if (!query) return setAnswer(null)
    const abort = new AbortController()
    const timer = window.setTimeout(async () => {
      let next: Answer
      try {
        next = { query, found: await api.search(query, abort.signal), error: null }
      } catch (err) {
        next = { query, found: null, error: err instanceof Error ? err.message : String(err) }
      }
      if (abort.signal.aborted) return
      setAnswer(next)
      setActive(0)
      const first = next.found?.results[0]
      if (goOn.current && first) latestPick.current(first)
      goOn.current = false
    }, TYPING_MS)
    return () => {
      window.clearTimeout(timer)
      abort.abort()
    }
  }, [query])

  const current = answer?.query === query
  const hits = answer?.found?.results ?? []

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return
    if (event.key === 'Enter') {
      if (current && hits[active]) pick(hits[active])
      else goOn.current = !current
    } else if (event.key === 'ArrowDown' && hits.length) setActive((active + 1) % hits.length)
    else if (event.key === 'ArrowUp' && hits.length) setActive((active + hits.length - 1) % hits.length)
    else return
    event.preventDefault()
  }

  return (
    <div className="wk-search-inner">
      <div className="wk-search-field">
        <Search aria-hidden />
        <input
          ref={input}
          value={text}
          placeholder="Search the wiki"
          aria-label="Search the wiki"
          role="combobox"
          aria-expanded={hits.length > 0}
          aria-controls={list}
          aria-activedescendant={hits[active] ? `${list}-${active}` : undefined}
          aria-autocomplete="list"
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          enterKeyHint="go"
          maxLength={500}
          onChange={(event) => setText(event.target.value)}
          onKeyDown={onKeyDown}
        />
        <button type="button" className="wk-key" aria-label="Close" onClick={onClose}>
          Esc
        </button>
      </div>
      {answer && (
        <div className="wk-search-results" aria-busy={!current}>
          {answer.error !== null && (
            <p className="wk-search-note" role="alert">
              The search didn't work: {answer.error}
            </p>
          )}
          {answer.found && !hits.length && (
            <p className="wk-search-none" role="status">
              Nothing found for “{answer.query}”
            </p>
          )}
          <ul id={list} role="listbox" aria-label="Results">
            {hits.map((hit, index) => (
              <Result key={hit.link + index} id={`${list}-${index}`} hit={hit} active={index === active} onActive={() => setActive(index)} onPick={() => pick(hit)} />
            ))}
          </ul>
          {answer.found?.problem && (
            <p className="wk-search-note" title={answer.found.problem}>
              Search by meaning isn't working now, so this is only by words.
            </p>
          )}
        </div>
      )}
    </div>
  )
}

type ResultProps = { id: string; hit: Hit; active: boolean; onActive: () => void; onPick: () => void }

function Result({ id, hit, active, onActive, onPick }: ResultProps) {
  const row = useRef<HTMLLIElement>(null)
  const { heading, title, path, snippet } = hit
  const place = [...path.map((page) => page.title), ...(heading === null ? [] : [title])].join(' / ')

  useEffect(() => {
    if (active) row.current?.scrollIntoView({ block: 'nearest' })
  }, [active])

  return (
    <li
      ref={row}
      id={id}
      role="option"
      aria-selected={active}
      className={cx('wk-result', active && 'wk-result--active')}
      // Only when it's moved: a list that scrolls under the mouse doesn't take the choice from the keys.
      onMouseMove={active ? undefined : onActive}
      // The focus stays in the field.
      onMouseDown={(event) => event.preventDefault()}
      onClick={onPick}
    >
      <FileText aria-hidden />
      <div>
        <div className="wk-result-title">{heading || title}</div>
        {place && <div className="wk-result-path">{place}</div>}
        {snippet && <div className="wk-result-text">{snippet}</div>}
      </div>
      {active && <CornerDownLeft aria-hidden />}
    </li>
  )
}
