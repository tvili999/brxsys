import { Banner, Button, Field, Input } from '@brxsys/ui-kit'
import { Check } from '@brxsys/ui-kit/icons'
import { useRef, useState } from 'react'
import { isOtherAddress } from './accounts'
import { api, type Server, type ServerForm as Form } from './api'
import { onEscape } from './onEscape'
import { useAction } from './useAction'

/** Adding a server, or changing the one given. */
export function ServerForm({ server, onSaved, onCancel }: { server?: Server; onSaved: () => void; onCancel: () => void }) {
  const [form, setForm] = useState<Form>({ name: server?.name ?? '', address: server?.address ?? '' })
  const save = useAction()
  const test = useAction()
  /** The address that answered. */
  const [answered, setAnswered] = useState<string | null>(null)
  /** The address as it's typed now, for an answer that comes later. */
  const typed = useRef(form.address)
  const disconnects = server && server.accounts > 0 && isOtherAddress(form.address, server.address)

  const set = (part: Partial<Form>) => {
    setForm((form) => ({ ...form, ...part }))
    save.clear()
    if (part.address === undefined) return
    typed.current = part.address
    setAnswered(null)
    test.clear()
  }

  const submit = () =>
    save.run(async () => {
      await (server ? api.change(server.id, form) : api.add(form))
      onSaved()
    })

  const runTest = () =>
    test.run(async () => {
      const { address } = form
      setAnswered(null)
      try {
        await api.test(address)
      } catch (err) {
        // What's typed by now is another one.
        if (typed.current === address) throw err
        return
      }
      if (typed.current === address) setAnswered(address)
    })

  return (
    <form
      className="server-form"
      onKeyDown={save.busy ? undefined : onEscape(onCancel)}
      onSubmit={(event) => {
        event.preventDefault()
        void submit()
      }}
    >
      <Field label="Name">
        <Input autoFocus maxLength={100} placeholder="Work" value={form.name} onChange={(event) => set({ name: event.target.value })} />
      </Field>
      <Field label="Address" error={test.error}>
        <Input
          mono
          inputMode="url"
          autoCapitalize="none"
          autoComplete="off"
          spellCheck={false}
          placeholder="https://gitlab.example.com"
          value={form.address}
          invalid={test.error !== null}
          onChange={(event) => set({ address: event.target.value })}
        />
      </Field>
      {answered !== null && (
        <p className="test-answer" role="status">
          <Check aria-hidden /> GitLab answers at this address.
        </p>
      )}
      {disconnects && (
        <Banner tone="peach" title={server.accounts === 1 ? 'This disconnects 1 account' : `This disconnects ${server.accounts} accounts`}>
          A token only goes to the address it was connected for. With another address, each user has to connect again.
        </Banner>
      )}
      {save.error && <Banner title="The server wasn’t saved">{save.error}</Banner>}
      <div className="form-actions">
        <Button className="form-test" onClick={() => void runTest()} loading={test.busy} disabled={test.busy || !form.address.trim()}>
          Test
        </Button>
        <Button variant="ghost" onClick={onCancel} disabled={save.busy}>
          Cancel
        </Button>
        <Button type="submit" variant="primary" loading={save.busy} disabled={save.busy || !form.name.trim() || !form.address.trim()}>
          {server ? 'Save' : 'Add'}
        </Button>
      </div>
    </form>
  )
}
