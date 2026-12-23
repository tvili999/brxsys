import { getModal } from '@brxsys/client'
import { useEffect, useState } from 'react'
import { errorMessage } from '../api'
import { DeletePage } from './DeletePage'
import { KeepPage } from './KeepPage'
import { ModalContent } from './ModalContent'
import { NamePage } from './NamePage'
import type { ModalPages } from './open'

/** The pages the UIs in the chat open in a system modal (`/name`, `/keep` and `/delete`). */
export function ModalPage({ page }: { page: keyof ModalPages }) {
  const modal = getModal()
  const [data, setData] = useState<Record<string, unknown> | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    modal?.context().then(
      ({ data }) => setData(typeof data === 'object' && data !== null ? (data as Record<string, unknown>) : {}),
      (err: unknown) => setError(errorMessage(err)),
    )
  }, [modal])

  if (!modal) return <p>The vault shows this page in a modal.</p>
  if (error !== null) {
    return (
      <ModalContent modal={modal} title="Something went wrong">
        <span role="alert">{error}</span>
      </ModalContent>
    )
  }
  if (!data) return null
  const id = typeof data.id === 'string' ? data.id : ''
  switch (page) {
    case 'name':
      return <NamePage modal={modal} name={typeof data.name === 'string' ? data.name : ''} taken={data.taken === true} />
    case 'keep':
      return <KeepPage modal={modal} id={id} />
    case 'delete':
      return <DeletePage modal={modal} id={id} />
  }
}
