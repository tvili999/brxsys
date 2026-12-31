import { getUi } from '@brxsys/client'
import { SettingsPage } from './settings/SettingsPage'
import { ShowUi } from './ShowUi'

/** Paths are relative to wherever the app is served, so only the end is checked. */
const isSettings = /\/settings\/?$/.test(window.location.pathname)

/** The package has the page of its UI (`/show`), for the agent's chat, and a settings page (`/settings`). */
export function App() {
  const ui = getUi()
  if (isSettings) return <SettingsPage />
  if (!ui) return <p className="outside">The agent shows the UIs made here in its chat.</p>
  return <ShowUi ui={ui} />
}
