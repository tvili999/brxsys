import { useAuth } from '../auth/AuthContext'
import type { LoginOptions } from '../login/loginOptions'
import { LoginView } from '../login/LoginView'
import { useLogin } from '../login/useLogin'

const PASSWORD_ONLY: LoginOptions = { passwordLogin: true, provider: null }

export function LoginPage() {
  const auth = useAuth()
  const login = useLogin({ signIn: auth.login, leaveForProvider: async () => null })
  return <LoginView login={login} options={PASSWORD_ONLY} autoFocusUsername />
}
