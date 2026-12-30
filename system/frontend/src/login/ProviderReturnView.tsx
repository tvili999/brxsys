import { LoginIntro } from './LoginIntro'
import type { IdentityProvider } from './loginOptions'

export function ProviderReturnView({ provider }: { provider: IdentityProvider }) {
  return (
    <main className="login" aria-busy>
      <LoginIntro title="Signing you in…">Checking your account with {provider.name}.</LoginIntro>
      <span className="bx-spinner login-spinner" aria-hidden />
      <p className="login-footer bx-caption">brxsys system</p>
    </main>
  )
}
