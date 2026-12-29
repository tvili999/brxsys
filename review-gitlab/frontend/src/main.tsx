import '@brxsys/ui-kit/styles.css'
import './index.css'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { ConnectPage } from './ConnectPage'
import { SettingsPage } from './SettingsPage'

const connecting = window.location.pathname.endsWith('/connect')
// It fills the viewer's place with that one's colour.
document.documentElement.classList.toggle('connecting', connecting)

createRoot(document.getElementById('root')!).render(<StrictMode>{connecting ? <ConnectPage /> : <SettingsPage />}</StrictMode>)
