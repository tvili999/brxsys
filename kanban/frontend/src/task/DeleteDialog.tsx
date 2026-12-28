import { Button, Modal } from '@brxsys/ui-kit'
import { Trash2 } from '@brxsys/ui-kit/icons'
import type { TaskDetail } from '../api'

/** Asks before the task is deleted. */
export function DeleteDialog({ open, task, onClose, onDelete }: { open: boolean; task: TaskDetail; onClose: () => void; onDelete: () => void }) {
  return (
    <Modal
      open={open}
      onClose={onClose}
      icon={<Trash2 />}
      tone="rose"
      title={`Delete #${task.id}?`}
      description={`“${task.title}”, its comments and files are deleted.${task.subtasks.length ? ' Its subtasks stay, as tasks of their own.' : ''}`}
      actions={
        <>
          <Button variant="ghost" onClick={onClose}>
            Keep it
          </Button>
          <Button variant="danger" onClick={onDelete}>
            Delete task
          </Button>
        </>
      }
    />
  )
}
