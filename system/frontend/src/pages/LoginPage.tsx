import { apiFetch } from '../api'
import { useAuth } from '../auth/AuthContext'
import { LoadingPage } from '../components/LoadingPage'
import { leavingForProvider } from '../login/leaveForProvider'
import type { LoginOptions } from '../login/loginOptions'
import { LoginView } from '../login/LoginView'
import { useLogin } from '../login/useLogin'
import { useLoginOptions } from '../login/useLoginOptions'
import { useReturnedFailure } from '../login/useReturnedFailure'

const leaveForProvider = leavingForProvider(() =>
  apiFetch('/api/auth/oidc/login', { method: 'POST' }),
)

export function LoginPage() {
  const options = useLoginOptions()
  return options ? <LoginWith options={options} /> : <LoadingPage />
}

function LoginWith({ options }: { options: LoginOptions }) {
  const auth = useAuth()
  const startFailure = useReturnedFailure()
  const login = useLogin({ signIn: auth.login, leaveForProvider, startFailure })
  return <LoginView login={login} options={options} autoFocusUsername={!options.provider} />
}
