import '@brxsys/ui-kit/styles.css'
import './index.css'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { SettingsPage } from './SettingsPage'

createRoot(document.getElementById('root')!).render(<StrictMode><SettingsPage /></StrictMode>)
