import { Button, Modal, Select } from '@brxsys/ui-kit'
import { ArrowRight } from '@brxsys/ui-kit/icons'
import type { Board, TaskDetail } from '../api'
import { useMoveDialog } from './useMoveDialog'

/** Moves the task to a column of another board. */
export function MoveDialog({ open, task, boards, onClose, onMove }: { open: boolean; task: TaskDetail; boards: Board[]; onClose: () => void; onMove: (column: number) => void }) {
  const { others, board, setBoard, columns, column, setColumn } = useMoveDialog(open, task.board_id, boards)
  return (
    <Modal
      open={open}
      onClose={onClose}
      icon={<ArrowRight />}
      title={`Move #${task.id} to another board`}
      description="It keeps its comments, files, subtasks and dependencies; its type becomes the board's type of the same name, else its default."
      actions={
        <>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" disabled={column === null} onClick={() => column !== null && onMove(column)}>
            Move
          </Button>
        </>
      }
    >
      {others.length ? (
        <div className="move-form">
          <label>
            <span>Board</span>
            <Select value={board ?? ''} onChange={(event) => setBoard(Number(event.target.value))}>
              {others.map((b) => (
                <option key={b.id} value={b.id}>
                  {b.name}
                </option>
              ))}
            </Select>
          </label>
          <label>
            <span>Column</span>
            <Select value={column ?? ''} onChange={(event) => setColumn(Number(event.target.value))}>
              {columns.map((c) => (
                <option key={c.id} value={c.id}>
                  {c.name}
                </option>
              ))}
            </Select>
          </label>
        </div>
      ) : (
        <p>There's no other board yet.</p>
      )}
    </Modal>
  )
}
