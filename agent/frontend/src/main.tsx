import '@brxsys/ui-kit/styles.css'
import './index.css'
import { ToastProvider } from '@brxsys/ui-kit'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import App from './App.tsx'

// The page's URLs (the API's included) are relative to it, so `/embed/` goes to `/embed`, keeping
// the session in the hash; the backend redirects it too, before the page's files would miss.
if (/\/embed\/$/.test(location.pathname)) {
  location.replace(location.pathname.slice(0, -1) + location.search + location.hash)
} else {
  createRoot(document.getElementById('root')!).render(
    <StrictMode>
      <ToastProvider>
        <App />
      </ToastProvider>
    </StrictMode>,
  )
}
