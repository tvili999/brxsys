import type { Modal } from '@brxsys/client'
import { api, type Entry } from '../api'
import { nameProblem, takenProblem } from '../names'
import { ModalContent } from './ModalContent'
import { NameForm } from './NameForm'
import type { ModalPages } from './open'

/**
 * Asks what to save the form's entry as. It only gives back the name: the form has the values, and
 * saves them itself.
 */
export function NamePage({ modal, name, taken }: { modal: Modal; name: string; taken: boolean }) {
  return (
    <ModalContent modal={modal} title="Save it permanently">
      <NameForm
        initial={name}
        initialError={taken ? (nameProblem(name) ?? takenProblem(name)) : null}
        hint="Lowercase letters, digits and dashes. It’s shared with everyone: agents and your environments can read it."
        action="Save"
        onCancel={() => modal.close()}
        onName={async (name) => {
          const entries = await api<Entry[]>('entries')
          if (entries.some((entry) => entry.shared && entry.name === name)) throw new Error(takenProblem(name))
          modal.close({ name } satisfies ModalPages['name']['result'])
        }}
      />
    </ModalContent>
  )
}
