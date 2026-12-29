import { useLayoutEffect, useRef } from 'react'

/**
 * For a page that scrolls, except while a wide tab has all of it: keeps the place it was scrolled to
 * for when the other tabs are back, with the tabs in view.
 */
export function useKeptScroll(wide: boolean) {
  const page = useRef<HTMLDivElement>(null)
  const place = useRef(0)
  const isWide = useRef(wide)

  useLayoutEffect(() => {
    if (isWide.current === wide) return
    isWide.current = wide
    if (wide || !page.current) return
    page.current.scrollTop = place.current
    const view = page.current.getBoundingClientRect()
    const tabs = page.current.querySelector('.task-tabs-bar')?.getBoundingClientRect()
    if (tabs && (tabs.bottom > view.bottom || tabs.top < view.top)) page.current.scrollTop += tabs.top - view.top
  }, [wide])

  const onScroll = () => {
    if (!isWide.current && page.current) place.current = page.current.scrollTop
  }
  return { ref: page, onScroll }
}
