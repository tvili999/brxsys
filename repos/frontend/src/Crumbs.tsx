import { ArrowLeft } from '@brxsys/ui-kit/icons'
import type { Place } from './pageHash'
import { PlaceLink } from './PlaceLink'

export type Crumb = { label: string; to: Place }

export function Crumbs({ above, here }: { above: Crumb[]; here: string }) {
  const back = above[above.length - 1]
  return (
    <nav className="crumbs" aria-label="Breadcrumb">
      <PlaceLink className="crumbs-back" to={back.to} aria-label={`Back to ${back.label}`}>
        <ArrowLeft aria-hidden />
      </PlaceLink>
      <ol>
        {above.map(({ label, to }) => (
          <li key={label}>
            <PlaceLink to={to} title={label}>
              {label}
            </PlaceLink>
          </li>
        ))}
        <li aria-current="page" title={here}>
          {here}
        </li>
      </ol>
    </nav>
  )
}
