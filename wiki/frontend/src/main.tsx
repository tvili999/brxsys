import '@brxsys/ui-kit/styles.css'
import './index.css'
import { ToastProvider } from '@brxsys/ui-kit'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import App from './App.tsx'
import { SearchSettingsPage } from './SearchSettings'

/** The settings page the system shows in the wiki's settings is `/settings`; paths are relative to
 * wherever the app is served, so only the end is checked. */
const isSettings = /\/settings\/?$/.test(window.location.pathname)

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <ToastProvider>
      {isSettings ? <SearchSettingsPage /> : <App />}
    </ToastProvider>
  </StrictMode>,
)
