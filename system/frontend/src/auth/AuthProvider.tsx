import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react'
import { ApiError, apiFetch, type ApiOptions } from '../api'
import { AuthContext, type AuthContextValue, type Session, type User } from './AuthContext'

const TOKEN_KEY = 'brxsys.token'
const RETRY_MS = 2000

// localStorage can throw (privacy modes, blocked storage); treat that as "no token".
function readToken(): string | null {
  try {
    return localStorage.getItem(TOKEN_KEY)
  } catch {
    return null
  }
}

function writeToken(token: string | null) {
  try {
    if (token) localStorage.setItem(TOKEN_KEY, token)
    else localStorage.removeItem(TOKEN_KEY)
  } catch {
    // Session still works in memory, it just won't survive a reload.
  }
}

export function AuthProvider({ children }: { children: ReactNode }) {
  const [token, setTokenState] = useState(readToken)
  // null while a stored token hasn't been validated yet.
  const [user, setUser] = useState<User | null>(null)

  const setSession = useCallback((token: string | null, user: User | null) => {
    writeToken(token)
    setTokenState(token)
    setUser(user)
  }, [])

  const startSession = useCallback(
    ({ token, user }: Session) => setSession(token, user),
    [setSession],
  )

  const logout = useCallback(() => setSession(null, null), [setSession])

  // Validate a stored token. Only a 401 discards it; other failures (e.g. the backend restarting)
  // are retried so a reload during a deploy doesn't log the user out.
  useEffect(() => {
    if (!token || user) return
    let cancelled = false
    let retry: number | undefined

    const check = async () => {
      try {
        const me = await apiFetch<User>('/api/auth/me', { token })
        if (!cancelled) setUser(me)
      } catch (err) {
        if (cancelled) return
        if (err instanceof ApiError && err.status === 401) logout()
        else retry = window.setTimeout(check, RETRY_MS)
      }
    }
    void check()

    return () => {
      cancelled = true
      window.clearTimeout(retry)
    }
  }, [token, user, logout])

  // Keep tabs in sync: logging in or out in one tab applies to the others.
  useEffect(() => {
    const onStorage = (event: StorageEvent) => {
      if (event.key !== TOKEN_KEY) return
      setTokenState(event.newValue)
      setUser(null)
    }
    window.addEventListener('storage', onStorage)
    return () => window.removeEventListener('storage', onStorage)
  }, [])

  const login = useCallback(
    async (username: string, password: string) => {
      const session = await apiFetch<Session>('/api/auth/login', {
        method: 'POST',
        body: { username, password },
      })
      startSession(session)
    },
    [startSession],
  )

  const authFetch = useCallback(
    async <T,>(path: string, options: Omit<ApiOptions, 'token'> = {}) => {
      try {
        return await apiFetch<T>(path, { ...options, token })
      } catch (err) {
        if (err instanceof ApiError && err.status === 401) logout()
        throw err
      }
    },
    [token, logout],
  )

  const value = useMemo<AuthContextValue>(
    () => ({
      status: token ? (user ? 'authenticated' : 'loading') : 'anonymous',
      user,
      token,
      login,
      startSession,
      logout,
      authFetch,
    }),
    [token, user, login, startSession, logout, authFetch],
  )

  return <AuthContext value={value}>{children}</AuthContext>
}
