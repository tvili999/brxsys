import { Button } from '@brxsys/ui-kit'
import { Pencil, Plus } from '@brxsys/ui-kit/icons'
import { Markdown } from '../Markdown'
import { MarkdownEditor } from '../MarkdownEditor'
import { Section } from './parts'
import { useDescription } from './useDescription'
import type { LoadedTask } from './useTask'

/** The description, and its editor. */
export function Description({ page }: { page: LoadedTask }) {
  const { task, fail } = page
  const { draft, setDraft, edit, cancel, save } = useDescription(page)
  const written = Boolean(task.description.trim())
  return (
    <Section
      className="task-section--description"
      title="Description"
      actions={
        draft === null &&
        written && (
          <Button size="sm" variant="ghost" icon={<Pencil />} onClick={edit}>
            Edit
          </Button>
        )
      }
    >
      {draft !== null ? (
        <MarkdownEditor
          label="Description"
          taskId={task.id}
          attachments={task.attachments}
          value={draft}
          onChange={setDraft}
          autoFocus
          focused
          rows={8}
          placeholder="What, why, and what done looks like. Paste screenshots straight in."
          onError={fail}
          onSubmit={() => void save()}
          actions={
            <>
              <Button size="sm" variant="ghost" onClick={cancel}>
                Cancel
              </Button>
              <Button size="sm" variant="primary" onClick={() => void save()}>
                Save
              </Button>
            </>
          }
        />
      ) : written ? (
        <div className="task-description" onDoubleClick={edit}>
          <Markdown text={task.description} files={task.attachments} />
        </div>
      ) : (
        <button type="button" className="dashed-row" onClick={() => setDraft('')}>
          <Plus aria-hidden />
          Add a description: what, why, and what done looks like
        </button>
      )}
    </Section>
  )
}
