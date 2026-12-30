import { useState } from 'react'
import type { ProviderFailure } from '../login/providerFailure'
import type { LeaveForProvider } from '../login/useLogin'

type Options = { leaveForProvider: LeaveForProvider; disconnect: () => Promise<void> }

export function useAccountConnection({ leaveForProvider, disconnect }: Options) {
  const [connecting, setConnecting] = useState(false)
  const [connectFailure, setConnectFailure] = useState<ProviderFailure | null>(null)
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
      setDisconnectError(err instanceof Error ? err.message : String(err))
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
