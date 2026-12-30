import { createContext, use } from 'react'
import type { ApiOptions } from '../api'

export type User = { id: number; username: string }

export type Session = { token: string; user: User }

export type AuthStatus = 'loading' | 'authenticated' | 'anonymous'

export type AuthContextValue = {
  status: AuthStatus
  user: User | null
  token: string | null
  login: (username: string, password: string) => Promise<void>
  startSession: (session: Session) => void
  logout: () => void
  /** apiFetch with the bearer token attached; a 401 response logs the user out. */
  authFetch: <T>(path: string, options?: Omit<ApiOptions, 'token'>) => Promise<T>
}

export const AuthContext = createContext<AuthContextValue | null>(null)

export function useAuth(): AuthContextValue {
  const auth = use(AuthContext)
  if (!auth) throw new Error('useAuth must be used inside <AuthProvider>')
  return auth
}
