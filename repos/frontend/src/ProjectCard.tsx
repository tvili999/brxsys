import { Avatar, Button, cx, formatTimeAgo } from '@brxsys/ui-kit'
import { GitPullRequest, TriangleAlert, Undo2 } from '@brxsys/ui-kit/icons'
import { useLayoutEffect, useRef, useState } from 'react'
import type { Favorite } from './favorites'
import type { HomeState } from './home'
import { hostName, type Host } from './hosts'
import type { Numbers } from './numbers'
import { PlaceLink } from './PlaceLink'
import { EVERY_OPEN_ONE } from './reviews'
import { StarButton } from './StarButton'

type ProjectCardProps = {
  favorite: Favorite
  state: HomeState
  host: Host | null
  isRemoved: boolean
  onToggle: () => void
  onFocusLost: () => void
}

export function ProjectCard({ favorite, state, host, isRemoved, onToggle, onFocusLost }: ProjectCardProps) {
  const { address, name, group } = favorite
  const card = useRef<HTMLLIElement>(null)
  const undo = useRef<HTMLButtonElement>(null)
  const star = useRef<HTMLButtonElement>(null)
  const isToggledHere = useRef(false)
  const [loseFocus] = useState(() => onFocusLost)

  useLayoutEffect(() => {
    if (isToggledHere.current) (isRemoved ? undo : star).current?.focus()
    isToggledHere.current = false
  }, [isRemoved])
  useLayoutEffect(() => {
    const element = card.current
    return () => {
      if (element?.contains(document.activeElement)) queueMicrotask(loseFocus)
    }
  }, [loseFocus])

  const toggle = () => {
    isToggledHere.current = true
    onToggle()
  }
  const trouble = isRemoved ? null : troubleOf(address, host, state)
  const place = [group, hostName(host?.address ?? new URL(address).origin)].filter(Boolean).join(' · ')
  return (
    <li ref={card} className={cx('project', isRemoved && 'project--removed', (trouble || isRemoved) && 'project--says')}>
      <Avatar name={name} size={38} aria-hidden />
      <div className="project-text">
        <PlaceLink className="project-name" to={{ kind: 'project', project: address, filter: EVERY_OPEN_ONE }} title={name}>
          {name}
        </PlaceLink>
        <span className="project-place" title={place}>
          {place}
        </span>
      </div>
      {!isRemoved && <StarButton ref={star} isOn name={name} onToggle={toggle} />}
      <div className="project-line">
        {isRemoved && (
          <>
            <span role="status">Removed</span>
            <Button ref={undo} size="sm" variant="soft" icon={<Undo2 />} aria-label={`Undo removing ${name}`} onClick={toggle}>
              Undo
            </Button>
          </>
        )}
        {trouble && (
          <span className="project-trouble">
            <TriangleAlert aria-hidden />
            {trouble}
          </span>
        )}
        {!isRemoved && !trouble && <ProjectNumbers numbers={state.numbers.get(address)} />}
      </div>
    </li>
  )
}

function ProjectNumbers({ numbers }: { numbers: Numbers | undefined }) {
  const open = numbers?.openReviews ?? null
  const activeAt = numbers?.activeAt ?? null
  return (
    <>
      {open !== null && (
        <span className="project-open" title="Open merge requests">
          <GitPullRequest aria-hidden />
          <span className="projects-wide">{open === 0 ? 'None' : open} open</span>
          <span className="projects-narrow">
            {open}
            <span className="bx-visually-hidden"> open merge requests</span>
          </span>
        </span>
      )}
      {activeAt && (
        <time className="project-active projects-wide" dateTime={activeAt} title={new Date(activeAt).toLocaleString()}>
          {formatTimeAgo(activeAt)}
        </time>
      )}
    </>
  )
}

function troubleOf(address: string, host: Host | null, { silent, isLookingForHosts, hostTroubles, projectTroubles }: HomeState): string | null {
  if (!host) {
    if (isLookingForHosts) return null
    return silent.length > 0 ? 'Can’t be reached' : 'Its git host isn’t set up any more'
  }
  const trouble = hostTroubles.get(host.address) ?? projectTroubles.get(address)
  switch (trouble?.kind) {
    case undefined:
      return null
    case 'connect':
      return 'Your account isn’t connected'
    case 'unreachable':
      return 'Can’t be reached'
    case 'missing':
      return 'It’s gone, or you can’t see it any more'
    case 'refused':
    case 'outdated':
      return trouble.said || 'It didn’t load'
  }
}
