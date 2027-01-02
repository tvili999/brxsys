import { getUi } from '@brxsys/client'
import { ShowUi } from './ShowUi'

/** The package has only the page of its UI (`/show`), for the agent's chat. */
export function App() {
  const ui = getUi()
  if (!ui) return <p className="outside">The agent shows the UIs made here in its chat.</p>
  return <ShowUi ui={ui} />
}
