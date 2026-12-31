import { useEffect, useState } from 'react'
import { ApiError } from '../api'
import { useAuth } from '../auth/AuthContext'
import { leavingForProvider } from '../login/leaveForProvider'
import { accountErrorText, accountFrom, type Account, type AccountAnswer } from './account'

export function useAccount() {
  const { authFetch } = useAuth()
  const [account, setAccount] = useState<Account | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)

  useEffect(() => {
    let left = false
    const load = async () => {
      try {
        const answer = await authFetch<AccountAnswer>('/api/auth/account')
        if (!left) setAccount(accountFrom(answer))
      } catch (err) {
        if (!left) setLoadError(accountErrorText(err))
      }
    }
    void load()
    return () => {
      left = true
    }
  }, [authFetch])

  const leaveForProvider = leavingForProvider(() =>
    authFetch('/api/auth/oidc/connect', { method: 'POST' }),
  )

  const disconnect = async () => {
    try {
      await authFetch('/api/auth/account/connection', { method: 'DELETE' })
    } catch (err) {
      const isGoneAlready = err instanceof ApiError && err.status === 404
      if (!isGoneAlready) throw err
    }
    setAccount((shown) => shown && { ...shown, connection: null })
  }

  return { account, loadError, leaveForProvider, disconnect }
}
