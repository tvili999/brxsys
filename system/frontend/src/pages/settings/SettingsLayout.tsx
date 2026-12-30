import { Nav, NavItem, PageHeader } from '@brxsys/ui-kit'
import type { LucideIcon } from '@brxsys/ui-kit/icons'
import { useRef, type ReactNode } from 'react'
import { useScrollActiveIntoView } from '../../useScrollActiveIntoView'

export type SettingsMenuItem = { id: string; label: string; Icon: LucideIcon }

type Props = {
  sections: readonly SettingsMenuItem[]
  current: string
  onSelect: (id: string) => void
  children: ReactNode
}

export function SettingsLayout({ sections, current, onSelect, children }: Props) {
  const nav = useRef<HTMLElement>(null)
  useScrollActiveIntoView(nav, current)

  return (
    <>
      <PageHeader title="Settings" />
      <div className="settings-layout">
        <Nav
          ref={nav}
          orientation="vertical"
          aria-label="Settings sections"
          className="settings-nav settings-tabs"
        >
          {sections.map(({ id, label, Icon }) => (
            <NavItem
              key={id}
              icon={<Icon />}
              active={id === current}
              onClick={() => onSelect(id)}
            >
              {label}
            </NavItem>
          ))}
        </Nav>
        <div className="settings-content">{children}</div>
      </div>
    </>
  )
}
