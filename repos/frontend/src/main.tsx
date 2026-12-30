import '@brxsys/ui-kit/styles.css'
import './index.css'
import './viewer.css'
import './tree.css'
import './files.css'
import './talk.css'
import './markdown.css'
import './comments.css'
import './projects.css'
import './picker.css'
import './project.css'
import './reviews.css'
import './tasks.css'
import './commits.css'
import './commitList.css'
import './merge.css'
import './graphLanes.css'
import './graph.css'
import './graphCommit.css'
import { getTaskView } from '@brxsys/client'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { OpenPage } from './OpenPage'
import { TaskPage } from './TaskPage'

// Closing the sheet of files steps back in the history, which mustn't undo going to a file.
window.history.scrollRestoration = 'manual'

const view = getTaskView()
// In a task the page has no margins of its own.
document.documentElement.classList.toggle('in-task', view !== null)

createRoot(document.getElementById('root')!).render(
  <StrictMode>{view ? <TaskPage view={view} /> : <OpenPage />}</StrictMode>,
)
