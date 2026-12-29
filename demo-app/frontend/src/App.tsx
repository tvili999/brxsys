import { Card, CardHeader, Container, DescriptionList, PageHeader } from '@brxsys/ui-kit'
import { useEffect, useState, useSyncExternalStore } from 'react'
import { ModalPage } from './ModalPage'
import { ModalsDemo } from './ModalsDemo'
import { session } from './session'
import { TaskViewPage } from './TaskViewPage'
import { FormUi } from './ui/FormUi'
import { ValueUi } from './ui/ValueUi'

type Me = { user: { id: number; username: string } | null }

/** The app's settings page (`/settings`), which the system shows in the app's settings. Paths are
 * relative to wherever the app is served, so only the end is checked. */
const isSettings = () => /\/settings\/?$/.test(window.location.pathname)
/** The modals demo (`/modals`), and the page it opens in a modal (`/modal`). */
const isModals = () => /\/modals\/?$/.test(window.location.pathname)
const isModal = () => /\/modal\/?$/.test(window.location.pathname)
/** The pages shown as UIs in the agent's chat (`/ui/value`, `/ui/form`). */
const isValueUi = () => /\/ui\/value\/?$/.test(window.location.pathname)
const isFormUi = () => /\/ui\/form\/?$/.test(window.location.pathname)
/** The page shown as a tab of the kanban's tasks (`/task`). */
const isTaskView = () => /\/task\/?$/.test(window.location.pathname)

export default function App() {
  if (isValueUi()) return <ValueUi />
  if (isFormUi()) return <FormUi />
  if (isTaskView()) return <TaskViewPage />
  if (isModals()) return <ModalsDemo />
  if (isModal()) return <ModalPage />
  return <Home />
}

function Home() {
  const state = useSyncExternalStore(session.subscribe, session.getState)
  const token = state.status === 'ready' ? state.grant.token : null
  const [me, setMe] = useState<Me | null>(null)

  // Asked through the backend, so it shows what the system tells the package.
  useEffect(() => {
    let cancelled = false
    session
      .fetch('api/me')
      .then((res) => res.json() as Promise<Me>)
      .then((data) => !cancelled && setMe(data))
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [token])

  if (isSettings()) {
    // No page margins: the system's settings column already places it.
    return (
      <div className="settings">
        <Card>
          <CardHeader
            title="Preferences"
            description="The demo app's own settings, shown in the system's settings."
          />
          <DescriptionList items={[{ label: 'Signed in as', value: me?.user?.username ?? '…' }]} />
        </Card>
      </div>
    )
  }

  return (
    <Container className="page">
      <PageHeader
        title="Hello world"
        description={me?.user ? `Signed in as ${me.user.username}` : undefined}
      />
    </Container>
  )
}
