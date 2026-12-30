import App from './App'
import { AuthProvider } from './auth/AuthProvider'
import { LoginPreviewPage } from './login-preview/LoginPreviewPage'
import { usePath } from './router'

export function Root() {
  if (usePath() === '/login-preview') return <LoginPreviewPage />
  return (
    <AuthProvider>
      <App />
    </AuthProvider>
  )
}
