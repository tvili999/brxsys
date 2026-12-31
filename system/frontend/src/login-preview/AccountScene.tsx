import { Container, useToast } from '@brxsys/ui-kit'
import { CircleUser } from '@brxsys/ui-kit/icons'
import { useState } from 'react'
import { returnAddress } from '../account/account'
import { AccountView } from '../account/AccountView'
import { useAccountConnection } from '../account/useAccountConnection'
import type { LeaveForProvider } from '../login/useLogin'
import { SETTINGS_SECTIONS } from '../pages/settings/sections'
import { SettingsLayout } from '../pages/settings/SettingsLayout'
import { SAMPLE_CONNECTION, type AccountPreviewState } from './previewStates'
import { useSampleWait } from './useSampleWait'

const ACCOUNT_SECTION = { id: 'account', label: 'Account', Icon: CircleUser }
const SECTIONS = [ACCOUNT_SECTION, ...SETTINGS_SECTIONS]

function useAccountScene(state: AccountPreviewState) {
  const wait = useSampleWait()
  const toast = useToast()
  const [account, setAccount] = useState(state.account)
  const [visit, setVisit] = useState(0)

  const leaveForProvider: LeaveForProvider = async () => {
    await wait()
    if (state.serverFails) return 'unreachable'
    setAccount({
      ...account,
      connection: { ...SAMPLE_CONNECTION, connectedAt: new Date().toISOString() },
    })
    setVisit((count) => count + 1)
    toast({ message: 'Authentik connected (sample)' })
    return null
  }

  const disconnect = async () => {
    await wait()
    if (state.serverFails) throw new Error('HTTP 502')
    setAccount({ ...account, connection: null })
    toast({ message: 'Authentik disconnected (sample)' })
  }

  const showOtherSection = () => toast({ tone: 'blue', message: 'The preview only has Account' })

  return { account, visit, leaveForProvider, disconnect, showOtherSection }
}

type AccountSceneModel = ReturnType<typeof useAccountScene>

export function AccountScene({ state }: { state: AccountPreviewState }) {
  const scene = useAccountScene(state)
  return (
    <Container className="page">
      <SettingsLayout
        sections={SECTIONS}
        current={ACCOUNT_SECTION.id}
        onSelect={(id) => id !== ACCOUNT_SECTION.id && scene.showOtherSection()}
      >
        <SampleAccount key={scene.visit} scene={scene} />
      </SettingsLayout>
    </Container>
  )
}

function SampleAccount({ scene }: { scene: AccountSceneModel }) {
  const connection = useAccountConnection(scene)
  return (
    <AccountView
      account={scene.account}
      connection={connection}
      returnAddress={returnAddress(window.location.origin)}
    />
  )
}
