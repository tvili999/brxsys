import { Card } from '@brxsys/ui-kit'
import { LoginIntro } from './LoginIntro'
import type { LoginOptions } from './loginOptions'
import { PasswordLogin } from './PasswordLogin'
import { ProviderLogin } from './ProviderLogin'
import type { LoginViewModel } from './useLogin'

type Props = { login: LoginViewModel; options: LoginOptions; autoFocusUsername?: boolean }

export function LoginView({ login, options, autoFocusUsername = false }: Props) {
  const { provider, passwordLogin } = options
  return (
    <main className="login">
      <LoginIntro title="Welcome back">Sign in to your brxsys system.</LoginIntro>
      <Card className="login-card">
        {provider && (
          <ProviderLogin login={login} provider={provider} passwordLogin={passwordLogin} />
        )}
        {provider && passwordLogin && <p className="login-divider">or</p>}
        {passwordLogin && (
          <PasswordLogin login={login} mainButton={!provider} autoFocus={autoFocusUsername} />
        )}
      </Card>
      <p className="login-footer bx-caption">brxsys system</p>
    </main>
  )
}
