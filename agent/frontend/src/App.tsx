import { useEffect } from 'react'
import { ChatPage } from './chat/ChatPage'
import { announcePage } from './chat/presence'
import { SettingsPage } from './Settings'

/** The app's settings page (`/settings`), which the system shows in the app's settings. Paths are
 * relative to wherever the app is served, so only the end is checked. */
const isSettings = () => /\/settings\/?$/.test(window.location.pathname)

/** The page of one session (`/embed#<id>`), for another package's page to embed. */
const isEmbed = () => /\/embed\/?$/.test(window.location.pathname)

export default function App() {
  // Some sounds only play while no page of the agent is visible, the settings included.
  useEffect(() => announcePage(), [])

  if (isSettings()) return <SettingsPage />
  if (isEmbed()) return <ChatPage embed />

  return <ChatPage />
}
