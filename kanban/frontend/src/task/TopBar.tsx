import { Button, Pill } from '@brxsys/ui-kit'
import { ArrowLeft, ArrowRight, Ellipsis, Link2, Trash2 } from '@brxsys/ui-kit/icons'
import { Menu, MenuItem } from '../Menu'
import { useCopyLink } from './useCopyLink'
import type { LoadedTask } from './useTask'

type Props = {
  page: LoadedTask
  /** Whether changes show up live. */
  live: boolean
  /** Whether narrow windows show the title here, in place of the header. */
  titled: boolean
  onBack: () => void
  onMove: () => void
  onDelete: () => void
}

/** The bar above the task: back to its board, and what can be done with the whole task. */
export function TopBar({ page: { task, fail }, live, titled, onBack, onMove, onDelete }: Props) {
  const copyLink = useCopyLink(fail)
  return (
    <div className="task-top">
      <button type="button" className="task-back" onClick={onBack}>
        <ArrowLeft aria-hidden />
        <span className="task-back-board">{task.board_name}</span>
        <span className="task-back-sep">/</span>
        <strong>#{task.id}</strong>
      </button>
      {titled && <h1 className="task-top-title">{task.title}</h1>}
      <div className="task-top-actions">
        <Pill className="task-top-wide" tone={live ? 'green' : 'neutral'} dot title={live ? 'Changes show up live' : 'Reconnecting'}>
          {live ? 'Live' : 'Offline'}
        </Pill>
        {/* On phones the pill and "Copy link" make room: the link is copied from the "⋯" menu. */}
        <Button size="sm" variant="ghost" icon={<Link2 />} className="task-top-wide" onClick={copyLink}>
          Copy link
        </Button>
        <Menu label="More" button={<Ellipsis aria-hidden />} buttonClassName="icon-round">
          {(close) => (
            <>
              <MenuItem role="menuitem" aria-checked={undefined} lead={<Link2 aria-hidden />} className="menu-item--phone" onClick={() => (close(), copyLink())}>
                Copy link
              </MenuItem>
              <MenuItem lead={<ArrowRight aria-hidden />} onClick={() => (close(), onMove())}>
                Move to another board…
              </MenuItem>
              <MenuItem lead={<Trash2 aria-hidden />} className="menu-item--danger" onClick={() => (close(), onDelete())}>
                Delete task
              </MenuItem>
            </>
          )}
        </Menu>
      </div>
    </div>
  )
}
