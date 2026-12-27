import { cx } from '@brxsys/ui-kit'
import { FileText } from '@brxsys/ui-kit/icons'
import type { TreePage } from '../api'
import type { Tree } from '../tree'

type Props = {
  id: string
  tree: Tree | null
  pages: TreePage[]
  /** The index of the one Enter takes. */
  active: number
  onPick: (page: TreePage) => void
}

/** Pages to link to. The focus stays where the title is typed. */
export function PageList({ id, tree, pages, active, onPick }: Props) {
  if (!pages.length) return <p className="wk-pick-none">No page has this in its title</p>
  return (
    <ul id={id} className="wk-pick" role="listbox" aria-label="Pages">
      {pages.map((page, index) => {
        const above = tree?.path(page.id) ?? []
        return (
          <li
            key={page.id}
            id={`${id}-${index}`}
            ref={(item) => {
              if (index === active) item?.scrollIntoView({ block: 'nearest' })
            }}
            role="option"
            aria-selected={index === active}
            className={cx(index === active && 'wk-pick--active')}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => onPick(page)}
          >
            <FileText aria-hidden />
            <span>{page.title}</span>
            {above.length > 0 && <small>{above.map((parent) => parent.title).join(' / ')}</small>}
          </li>
        )
      })}
    </ul>
  )
}
