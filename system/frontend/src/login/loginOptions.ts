import { apiFetch } from '../api'

export type IdentityProvider = { name: string }

export type LoginOptions =
  | { passwordLogin: true; provider: IdentityProvider | null }
  | { passwordLogin: false; provider: IdentityProvider }

type LoginOptionsAnswer =
  | { password_login: true; provider: IdentityProvider | null }
  | { password_login: false; provider: IdentityProvider }

export async function fetchLoginOptions(): Promise<LoginOptions> {
  return loginOptionsFrom(await apiFetch<LoginOptionsAnswer>('/api/auth/options'))
}

export function loginOptionsFrom(answer: LoginOptionsAnswer): LoginOptions {
  return answer.password_login
    ? { passwordLogin: true, provider: answer.provider }
    : { passwordLogin: false, provider: answer.provider }
}
