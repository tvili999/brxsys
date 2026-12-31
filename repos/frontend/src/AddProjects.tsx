import { Button, IconButton, Input, Modal } from '@brxsys/ui-kit'
import { ArrowLeft, Search, X } from '@brxsys/ui-kit/icons'
import { useEffect, useRef, useState, useSyncExternalStore, type RefObject } from 'react'
import { ConnectFrame } from './ConnectFrame'
import type { Home } from './home'
import { hostName, type Host } from './hosts'
import { HostSection } from './HostSection'
import { Picker } from './picker'
import { system } from './session'

const hasKeyboard = () => window.matchMedia('(hover: hover)').matches

export type Connecting = { host: Host; page: string }

type AddProjectsProps = {
  open: boolean
  home: Home
  hosts: Host[]
  connecting: Connecting | null
  onConnect: (host: Connecting | null) => void
  onClose: () => void
}

export function AddProjects({ open, connecting, onConnect, onClose, ...rest }: AddProjectsProps) {
  const leave = connecting ? () => onConnect(null) : onClose
  const title = connecting ? `Connect ${hostName(connecting.host.address)}` : 'Add projects'
  const search = useRef<HTMLInputElement>(null)
  const back = useRef<HTMLButtonElement>(null)
  const isConnecting = connecting !== null

  useEffect(() => {
    if (!open) return
    if (isConnecting) back.current?.focus()
    else if (hasKeyboard()) search.current?.focus()
  }, [open, isConnecting])

  return (
    <Modal
      open={open}
      onClose={leave}
      className="picker"
      title={
        <span className="picker-title">
          {connecting && <IconButton ref={back} variant="ghost" icon={<ArrowLeft />} label="Back to the projects" onClick={leave} />}
          <span>{title}</span>
          <IconButton variant="ghost" icon={<X />} label="Close" onClick={onClose} />
        </span>
      }
      actions={
        !connecting && (
          <Button variant="primary" className="picker-done" onClick={onClose}>
            Done
          </Button>
        )
      }
    >
      {open && <Choices searchRef={search} connecting={connecting} onConnect={onConnect} {...rest} />}
    </Modal>
  )
}

type ChoicesProps = Omit<AddProjectsProps, 'open' | 'onClose'> & { searchRef: RefObject<HTMLInputElement | null> }

function Choices({ home, hosts, connecting, onConnect, searchRef }: ChoicesProps) {
  const [picker] = useState(() => new Picker(system))
  const { search, hosts: listed } = useSyncExternalStore(picker.subscribe, picker.snapshot)
  const { favorites, isLookingForHosts } = useSyncExternalStore(home.subscribe, home.snapshot)
  const chosen = new Set(favorites?.map(({ address }) => address))

  useEffect(() => picker.showHosts(hosts), [picker, hosts])
  useEffect(() => () => picker.close(), [picker])

  if (connecting) {
    const { host, page } = connecting
    const goOn = () => {
      onConnect(null)
      home.retryHost(host.address)
      void picker.load(host.address)
    }
    return <ConnectFrame pkg={host.provider.pkg} name={host.provider.name} page={page} onConnected={goOn} />
  }
  return (
    <>
      <Input
        icon={<Search />}
        ref={searchRef}
        type="search"
        autoComplete="off"
        spellCheck={false}
        aria-label="Search your projects"
        placeholder="Search your projects"
        value={search}
        onChange={(event) => picker.search(event.target.value)}
      />
      <div className="picker-hosts">
        {listed.map((own) => (
          <HostSection
            key={own.host.address}
            own={own}
            search={search.trim()}
            chosen={chosen}
            onToggle={(project) => home.toggle(project)}
            onRetry={() => void picker.load(own.host.address)}
            onConnect={(page) => onConnect({ host: own.host, page })}
          />
        ))}
        {isLookingForHosts && (
          <p className="picker-note" role="status">
            Looking for more git hosts…
          </p>
        )}
      </div>
    </>
  )
}
