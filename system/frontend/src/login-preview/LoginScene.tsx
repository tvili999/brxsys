import { useToast } from '@brxsys/ui-kit'
import { useState } from 'react'
import { LoginView } from '../login/LoginView'
import { ProviderReturnView } from '../login/ProviderReturnView'
import { useLogin, type LeaveForProvider } from '../login/useLogin'
import { SAMPLE_PROVIDER, type LoginPreviewState } from './previewStates'
import { useSampleWait } from './useSampleWait'

function useLoginScene(state: LoginPreviewState) {
  const wait = useSampleWait()
  const toast = useToast()
  const [returning, setReturning] = useState(state.stopsAt === 'returning')
  const [visit, setVisit] = useState(0)

  const showSignedIn = () => {
    toast({ message: 'Signed in (sample)' })
    setVisit((count) => count + 1)
  }

  const signIn = async () => {
    await wait()
    if (state.refusesPassword) throw new Error('invalid username or password')
    showSignedIn()
  }

  const leaveForProvider: LeaveForProvider = async () => {
    await wait()
    if (state.providerFailure === 'unreachable') return 'unreachable'
    setReturning(true)
    await wait()
    setReturning(false)
    if (!state.providerFailure) showSignedIn()
    return null
  }

  return { returning, visit, signIn, leaveForProvider }
}

export function LoginScene({ state }: { state: LoginPreviewState }) {
  const { returning, visit, signIn, leaveForProvider } = useLoginScene(state)
  if (returning) return <ProviderReturnView provider={SAMPLE_PROVIDER} />
  return (
    <SampleLogin key={visit} state={state} signIn={signIn} leaveForProvider={leaveForProvider} />
  )
}

type SampleLoginProps = {
  state: LoginPreviewState
  signIn: () => Promise<void>
  leaveForProvider: LeaveForProvider
}

function SampleLogin({ state, signIn, leaveForProvider }: SampleLoginProps) {
  const login = useLogin({ signIn, leaveForProvider, startFailure: state.providerFailure })
  const shown = state.stopsAt === 'opening' ? { ...login, waitingFor: 'provider' as const } : login
  return <LoginView login={shown} options={state.options} />
}
