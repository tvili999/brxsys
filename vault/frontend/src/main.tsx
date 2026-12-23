import '@brxsys/ui-kit/styles.css'
import './index.css'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { ToastProvider } from '@brxsys/ui-kit'
import App from './App.tsx'
import { ShowUi } from './show/ShowUi.tsx'

/** The page of the UI `show` in the agent's chat; the reply around it shows through. */
const isShow = /\/show\/?$/.test(window.location.pathname)
if (isShow) document.documentElement.classList.add('show-page')

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <ToastProvider>
      {isShow ? <ShowUi /> : <App />}
    </ToastProvider>
  </StrictMode>,
)
