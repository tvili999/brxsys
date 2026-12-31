import { useRef, useState } from 'react'
import { errorMessage, type Entry } from '../api'
import { placeIn, placeOf, type Place } from './moving'
import { createFolder, moveSecrets } from './requests'
import type { FolderNode } from './tree'

type Step = 'closed' | 'picking' | 'naming'

type Options = {
  secrets: Entry[]
  reload: () => Promise<void>
  onMoved: (moved: Entry[], place: Place) => void
}

export function useMoveSecrets({ secrets, reload, onMoved }: Options) {
  const [step, setStep] = useState<Step>('closed')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const running = useRef(false)

  const goTo = (next: Step) => {
    if (running.current) return
    setError(null)
    setStep(next)
  }

  const run = async (change: () => Promise<Place>) => {
    if (running.current) return
    running.current = true
    setBusy(true)
    setError(null)
    try {
      const place = await change()
      await reload()
      setStep('closed')
      onMoved(secrets, place)
    } catch (err) {
      setError(errorMessage(err))
      await reload()
    } finally {
      running.current = false
      setBusy(false)
    }
  }

  return {
    step,
    secrets,
    busy,
    error,
    ask: () => goTo('picking'),
    nameNewFolder: () => goTo('naming'),
    cancel: () => goTo('closed'),
    moveTo: (folder: FolderNode | null) =>
      run(async () => {
        await moveSecrets(secrets, folder?.id ?? null)
        return placeOf(folder)
      }),
    moveToNew: (name: string, parent: FolderNode | null) =>
      run(async () => {
        const created = await createFolder(name, parent)
        setStep('picking')
        await moveSecrets(secrets, created.id)
        return placeIn(parent, created)
      }),
  }
}

export type MoveSecrets = ReturnType<typeof useMoveSecrets>
