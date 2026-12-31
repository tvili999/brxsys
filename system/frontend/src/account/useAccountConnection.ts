import { useState } from 'react'
import type { ProviderFailure } from '../login/providerFailure'
import type { LeaveForProvider } from '../login/useLogin'
import { accountErrorText } from './account'

type Options = {
  leaveForProvider: LeaveForProvider
  disconnect: () => Promise<void>
  startFailure?: ProviderFailure | null
}

export function useAccountConnection({
  leaveForProvider,
  disconnect,
  startFailure = null,
}: Options) {
  const [connecting, setConnecting] = useState(false)
  const [connectFailure, setConnectFailure] = useState(startFailure)
  const [asking, setAsking] = useState(false)
  const [disconnecting, setDisconnecting] = useState(false)
  const [disconnectError, setDisconnectError] = useState<string | null>(null)

  const connect = async () => {
    setConnecting(true)
    setConnectFailure(null)
    try {
      const failure = await leaveForProvider()
      if (failure === null) return
      setConnectFailure(failure)
      setConnecting(false)
    } catch (err) {
      setConnecting(false)
      throw err
    }
  }

  const askToDisconnect = () => {
    setDisconnectError(null)
    setAsking(true)
  }

  const keepConnected = () => {
    if (!disconnecting) setAsking(false)
  }

  const confirmDisconnect = async () => {
    setDisconnecting(true)
    setDisconnectError(null)
    try {
      await disconnect()
      setAsking(false)
    } catch (err) {
      setDisconnectError(accountErrorText(err))
    } finally {
      setDisconnecting(false)
    }
  }

  return {
    connecting,
    connectFailure,
    connect,
    asking,
    askToDisconnect,
    keepConnected,
    disconnecting,
    disconnectError,
    confirmDisconnect,
  }
}

export type AccountConnectionViewModel = ReturnType<typeof useAccountConnection>
