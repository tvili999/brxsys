import '@brxsys/ui-kit/styles.css'
import './index.css'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { ToastProvider } from '@brxsys/ui-kit'
import App from './App.tsx'
import { ModalPage } from './modal/ModalPage.tsx'
import type { ModalPages } from './modal/open.ts'
import { RequestUi } from './request/RequestUi.tsx'
import { ShowUi } from './show/ShowUi.tsx'
import { TotpPreview } from './totp/preview/TotpPreview.tsx'

/** The pages of the UIs in the agent's chat; the reply around them shows through. */
const ui = /\/(show|request)\/?$/.exec(window.location.pathname)?.[1]
if (ui) document.documentElement.classList.add('chat-page')
/** The pages those open in a system modal. */
const modal = /\/(name|keep|delete)\/?$/.exec(window.location.pathname)?.[1] as keyof ModalPages | undefined
if (modal) document.documentElement.classList.add('modal-page')
const isTotpPreview = /\/totp-preview\/?$/.test(window.location.pathname)

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <ToastProvider>
      {ui === 'show' ? (
        <ShowUi />
      ) : ui === 'request' ? (
        <RequestUi />
      ) : modal ? (
        <ModalPage page={modal} />
      ) : isTotpPreview ? (
        <TotpPreview />
      ) : (
        <App />
      )}
    </ToastProvider>
  </StrictMode>,
)
