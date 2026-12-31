import { useState } from 'react'
import type { ProviderFailure } from './providerFailure'

export type LeaveForProvider = () => Promise<ProviderFailure | null>

type Options = {
  signIn: (username: string, password: string) => Promise<void>
  leaveForProvider: LeaveForProvider
  startFailure?: ProviderFailure | null
}

export function useLogin({ signIn, leaveForProvider, startFailure = null }: Options) {
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [passwordError, setPasswordError] = useState<string | null>(null)
  const [providerFailure, setProviderFailure] = useState(startFailure)
  const [waitingFor, setWaitingFor] = useState<'password' | 'provider' | null>(null)

  const startWaitingFor = (method: 'password' | 'provider') => {
    setWaitingFor(method)
    setPasswordError(null)
    setProviderFailure(null)
  }

  const submitPassword = async () => {
    startWaitingFor('password')
    try {
      await signIn(username, password)
    } catch (err) {
      setPasswordError(err instanceof Error ? err.message : String(err))
      setWaitingFor(null)
    }
  }

  const continueWithProvider = async () => {
    startWaitingFor('provider')
    try {
      const failure = await leaveForProvider()
      if (failure === null) return
      setProviderFailure(failure)
      setWaitingFor(null)
    } catch (err) {
      setWaitingFor(null)
      throw err
    }
  }

  return {
    username,
    setUsername,
    password,
    setPassword,
    passwordError,
    providerFailure,
    waitingFor,
    submitPassword,
    continueWithProvider,
  }
}

export type LoginViewModel = ReturnType<typeof useLogin>
