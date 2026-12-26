import { Button, cx, Field, Modal, Select } from '@brxsys/ui-kit'
import { FileText, FolderInput, House } from '@brxsys/ui-kit/icons'
import { useState } from 'react'
import { indent, type Place, type Tree } from './tree'

type Props = {
  tree: Tree
  /** The page to move; the dialog is open while there's one. */
  page: number | null
  onClose: () => void
  onMove: (id: number, place: Place) => void
}

/** Moves a page without dragging: the page to put it under, and its place there. */
export function MoveDialog({ page, onClose, ...props }: Props) {
  return (
    <Modal
      open={page !== null}
      onClose={onClose}
      className="wk-move"
      icon={<FolderInput />}
      title="Move the page"
      description={page === null ? undefined : `“${props.tree.get(page)?.title ?? ''}”${props.tree.children(page).length ? ', with its subpages' : ''}`}
    >
      {page !== null && props.tree.get(page) && <MoveForm key={page} page={page} onClose={onClose} {...props} />}
    </Modal>
  )
}

function MoveForm({ tree, page, onClose, onMove }: Props & { page: number }) {
  const from = tree.get(page)!
  const [parent, setParent] = useState(from.parent_id)
  const siblings = tree.children(parent).filter((sibling) => sibling.id !== page)
  /** The index picked; none is where the page is now, or the end of another parent. */
  const [picked, setPicked] = useState<number | null>(null)
  const index = Math.min(picked ?? (parent === from.parent_id ? from.position : siblings.length), siblings.length)
  const targets = [{ id: null, title: 'The top of the wiki', depth: 0 }, ...tree.pages.map((p) => ({ ...p, depth: p.depth + 1 }))]

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault()
        onMove(page, { parent, index })
        onClose()
      }}
    >
      <fieldset className="wk-targets">
        <legend>Under</legend>
        {targets.map((target) => {
          const disabled = tree.isWithin(target.id, page)
          return (
            <label
              key={target.id ?? 'top'}
              className={cx('wk-target', disabled && 'wk-target--disabled')}
              style={{ paddingLeft: 10 + indent(target.depth) }}
            >
              <input
                type="radio"
                name="parent"
                checked={parent === target.id}
                disabled={disabled}
                onChange={() => {
                  setParent(target.id)
                  setPicked(null)
                }}
              />
              {target.id === null ? <House aria-hidden /> : <FileText aria-hidden />}
              <span>{target.title}</span>
            </label>
          )
        })}
      </fieldset>
      <Field label="Place">
        <Select value={index} onChange={(event) => setPicked(Number(event.target.value))}>
          <option value={0}>First</option>
          {siblings.map((sibling, at) => (
            <option key={sibling.id} value={at + 1}>
              After “{sibling.title}”
            </option>
          ))}
        </Select>
      </Field>
      <div className="wk-move-actions">
        <Button variant="ghost" onClick={onClose}>
          Cancel
        </Button>
        <Button variant="primary" type="submit" disabled={parent === from.parent_id && index === from.position}>
          Move
        </Button>
      </div>
    </form>
  )
}
