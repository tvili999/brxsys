import { getTaskView, type TaskViewContext } from '@brxsys/client'
import { Card, CardHeader, DescriptionList, EmptyState } from '@brxsys/ui-kit'
import { useEffect, useState } from 'react'

/** The app's tab in the kanban's tasks (`/task`): the task's title and its `demo` metadata, as they
 * change. The backend's `task_view.rs` lists it. */
export function TaskViewPage() {
  const view = getTaskView()
  const [context, setContext] = useState<TaskViewContext | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (!view) return
    view.context().then(setContext, (err: unknown) => setError(err instanceof Error ? err.message : String(err)))
    return view.onChange(setContext)
  }, [view])

  if (!view) return <EmptyState title="Not in a task" description="The kanban shows this page in tasks with “demo” metadata." />
  return (
    <div className="task-view">
      {error !== null && <p role="alert">{error}</p>}
      {context && (
        <Card>
          <CardHeader title={context.task.title} description="What the demo app knows of this task." />
          <DescriptionList items={[{ label: 'demo', value: <span data-testid="demo">{context.metadata.demo}</span> }]} />
        </Card>
      )}
    </div>
  )
}
