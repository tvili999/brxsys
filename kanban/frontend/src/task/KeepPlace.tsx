import { Component, createRef, type ReactNode } from 'react'

type Props = {
  className?: string
  /** Selects the items whose place is kept. */
  item: string
  children: ReactNode
}
type Place = { item: Element; top: number }

/** The nearest box around an element that scrolls up and down. */
function scrollerOf(element: Element): Element | null {
  for (let at = element.parentElement; at; at = at.parentElement) {
    if (/auto|scroll/.test(getComputedStyle(at).overflowY) && at.scrollHeight > at.clientHeight) return at
  }
  return document.scrollingElement
}

/**
 * A list that new items come in at the top of. Once it's scrolled into, what's being read stays
 * where it is when the list changes. Browsers do that by themselves, but not all of them
 * (`overflow-anchor`), so it's turned off here for the ones that do. A class, as only those can
 * look at the page right before it changes.
 */
export class KeepPlace extends Component<Props> {
  private list = createRef<HTMLDivElement>()

  getSnapshotBeforeUpdate(): Place[] {
    const list = this.list.current
    const scroller = list && scrollerOf(list)
    if (!list || !scroller) return []
    const top = Math.max(0, scroller === document.scrollingElement ? 0 : scroller.getBoundingClientRect().top)
    // The list's start is in view: new items show up there.
    if (list.getBoundingClientRect().top >= top) return []
    // The first one in view, and those after it in case it goes.
    const items = [...list.querySelectorAll(this.props.item)]
    const first = items.findIndex((item) => item.getBoundingClientRect().bottom > top)
    return first < 0 ? [] : items.slice(first, first + 5).map((item) => ({ item, top: item.getBoundingClientRect().top }))
  }

  componentDidUpdate(_props: Props, _state: unknown, places: Place[]) {
    const place = places.find(({ item }) => item.isConnected)
    if (!place) return
    const moved = place.item.getBoundingClientRect().top - place.top
    const scroller = scrollerOf(place.item)
    if (moved && scroller) scroller.scrollTop += moved
  }

  render() {
    return (
      <div className={this.props.className} ref={this.list} style={{ overflowAnchor: 'none' }}>
        {this.props.children}
      </div>
    )
  }
}
