import '@brxsys/ui-kit/styles.css'
import './index.css'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { ToastProvider } from '@brxsys/ui-kit'
import App from './App.tsx'
import { RequestUi } from './request/RequestUi.tsx'
import { ShowUi } from './show/ShowUi.tsx'

/** The pages of the UIs in the agent's chat; the reply around them shows through. */
const ui = /\/(show|request)\/?$/.exec(window.location.pathname)?.[1]
if (ui) document.documentElement.classList.add('chat-page')

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <ToastProvider>
      {ui === 'show' ? <ShowUi /> : ui === 'request' ? <RequestUi /> : <App />}
    </ToastProvider>
  </StrictMode>,
)
