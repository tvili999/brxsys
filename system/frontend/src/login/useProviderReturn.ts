import { useToast } from '@brxsys/ui-kit'
import { useEffect, useRef } from 'react'
import { apiFetch } from '../api'
import { useAuth } from '../auth/AuthContext'
import { navigate } from '../router'
import { finishAtSystem, type Finished } from './finishAtSystem'
import type { ProviderFailure } from './providerFailure'
import { CALLBACK_PATH, providerReturnIn, withFailure, type ProviderAnswer } from './providerReturn'

const ACCOUNT_PATH = '/settings/account'

export function useProviderReturn() {
  const { token, startSession } = useAuth()
  const toast = useToast()
  const handled = useRef(false)

  useEffect(() => {
    if (handled.current) return
    handled.current = true

    const goTo = (path: string) => navigate(path, { replace: true })
    const showFailure = (failure: ProviderFailure) =>
      goTo(withFailure(token ? ACCOUNT_PATH : '/', failure))

    const finish = async (answer: ProviderAnswer) => {
      const result = await finishAtSystem(() =>
        apiFetch<Finished>('/api/auth/oidc/finish', { method: 'POST', body: answer, token }),
      )
      switch (result.outcome) {
        case 'logged_in':
          startSession(result)
          goTo('/')
          break
        case 'connected':
          goTo(ACCOUNT_PATH)
          toast({ message: 'Account connected' })
          break
        case 'failed':
          showFailure(result.failure)
      }
    }

    const returned = providerReturnIn(window.location.search)
    goTo(CALLBACK_PATH)
    if ('failure' in returned) showFailure(returned.failure)
    else void finish(returned.answer)
  }, [token, startSession, toast])
}
