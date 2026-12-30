import { Banner, Button } from '@brxsys/ui-kit'
import type { IdentityProvider } from './loginOptions'
import { providerFailureText } from './providerFailure'
import type { LoginViewModel } from './useLogin'

type Props = { login: LoginViewModel; provider: IdentityProvider; passwordLogin: boolean }

export function ProviderLogin({ login, provider, passwordLogin }: Props) {
  const waiting = login.waitingFor === 'provider'
  const failure =
    login.providerFailure &&
    providerFailureText(login.providerFailure, {
      providerName: provider.name,
      passwordInstead: passwordLogin,
    })
  return (
    <div className="login-provider">
      {failure && <Banner title={failure.title}>{failure.nextStep}</Banner>}
      <Button
        variant="primary"
        block
        loading={waiting}
        disabled={login.waitingFor !== null}
        onClick={() => void login.continueWithProvider()}
      >
        {waiting ? `Opening ${provider.name}…` : `Continue with ${provider.name}`}
      </Button>
    </div>
  )
}
