import { apiFetch } from '../api'

export type IdentityProvider = { name: string }

export type LoginOptions =
  | { passwordLogin: true; provider: IdentityProvider | null }
  | { passwordLogin: false; provider: IdentityProvider }

type LoginOptionsAnswer = { password_login: true; provider: IdentityProvider | null }

export async function fetchLoginOptions(): Promise<LoginOptions> {
  const { password_login, provider } = await apiFetch<LoginOptionsAnswer>('/api/auth/options')
  return { passwordLogin: password_login, provider }
}
