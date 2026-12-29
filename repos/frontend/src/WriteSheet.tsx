import { Button, useBackToClose } from '@brxsys/ui-kit'
import { useLayoutEffect, useRef } from 'react'
import { elementId, type Item } from './files'
import { whereNow, type Thing } from './grouped'
import { topOfRow } from './keepPlace'
import { ROW_PX } from './Lines'
import { NewWriter } from './Things'
import { useDesk } from './useDesk'
import { useKeyboard } from './useKeyboard'

/** Newer changes than those shown. */
export type News = { coming: boolean; show: () => void }

/** On a phone a new comment is written at the bottom of the screen, with its lines in sight above. */
export function WriteSheet({ thing, items, news }: { thing: Thing; items: Item[]; news: News | null }) {
  const { write } = useDesk()
  const sheet = useRef<HTMLDivElement>(null)
  const hidden = useKeyboard(sheet)
  useBackToClose(true, () => write(null))
  const { spot } = thing
  const file = spot.kind === 'lines' ? items[spot.file].id : null
  const last = spot.kind === 'lines' ? spot.to : 0

  useLayoutEffect(() => {
    const element = sheet.current
    if (!element || file === null) return
    const show = () => {
      const card = document.getElementById(elementId(file))
      const top = card && topOfRow(card, last)
      if (top === null) return
      const bottom = top + ROW_PX
      const free = element.getBoundingClientRect().top
      // Under the file's name, and with a line more, so that one can be picked too.
      if (bottom + ROW_PX > free) window.scrollBy(0, bottom + ROW_PX - free)
      else if (top < 60) window.scrollBy(0, top - 60)
    }
    show()
    const observer = new ResizeObserver(show)
    observer.observe(element)
    return () => observer.disconnect()
  }, [file, last, hidden])

  return (
    <div ref={sheet} className="write-sheet" role="dialog" aria-label="Write a comment" style={{ bottom: hidden }}>
      <span className="write-sheet-grip" aria-hidden />
      <div role="status">
        {news && (
          <div className="write-sheet-news">
            <span>There are new changes.{spot.kind === 'lines' && ' Your comment goes to the ones you see.'}</span>
            <Button size="sm" variant="soft" loading={news.coming} onClick={news.show}>
              Show them
            </Button>
          </div>
        )}
      </div>
      <NewWriter id={thing.id} name={whereNow(thing).name} />
    </div>
  )
}
