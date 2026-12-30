import type { ComponentProps, MouseEvent } from 'react'
import { goTo, urlOf, type Place } from './pageHash'

type PlaceLinkProps = Omit<ComponentProps<'a'>, 'href' | 'onClick'> & { to: Place; onOpen?: () => void }

const opensElsewhere = (event: MouseEvent) => event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey

export function PlaceLink({ to, onOpen, ...props }: PlaceLinkProps) {
  return (
    <a
      {...props}
      href={urlOf(to)}
      onClick={(event) => {
        if (opensElsewhere(event)) return
        event.preventDefault()
        onOpen?.()
        goTo(to)
      }}
    />
  )
}
