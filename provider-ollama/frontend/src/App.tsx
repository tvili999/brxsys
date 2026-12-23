import { Banner, Button, Card, CardHeader, Code, Field, Input, List, ListItem, Pill, Stack } from '@brxsys/ui-kit'
import { useCallback, useEffect, useState } from 'react'
import { session } from './session'

type Server = { address: string; context_length: number | null }
type Model = {
  name: string
  size: string
  quantization: string
  context_window: number | null
  tools: boolean
  vision: boolean
}
/** What the server says its models are, or why it doesn't; null while it's asked. */
type Answer = { models: Model[] } | { error: string } | null

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await session.fetch(`api/${path}`, init)
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as { error?: string } | null
    throw new Error(body?.error ?? `request failed (${response.status})`)
  }
  return (response.status === 204 ? undefined : await response.json()) as T
}

const messageOf = (err: unknown) => (err instanceof Error ? err.message : String(err))

/** The provider has only a settings page (`/settings`), which the system shows in its settings:
 * where the Ollama server is, and the models the agent gets from it. */
export default function App() {
  const [server, setServer] = useState<Server | null>(null)
  const [answer, setAnswer] = useState<Answer>(null)
  const [error, setError] = useState<{ title: string; message: string } | null>(null)
  const [address, setAddress] = useState('')
  const [contextLength, setContextLength] = useState('')
  const [busy, setBusy] = useState<'loading' | 'saving' | 'removing' | null>('loading')

  const show = useCallback((server: Server | null) => {
    setServer(server)
    setAddress(server?.address ?? '')
    setContextLength(server?.context_length?.toString() ?? '')
  }, [])

  const loadModels = useCallback(async () => {
    setAnswer(null)
    try {
      setAnswer({ models: await request<Model[]>('models') })
    } catch (err) {
      setAnswer({ error: messageOf(err) })
    }
  }, [])

  useEffect(() => {
    request<{ server: Server | null }>('server')
      .then(({ server }) => {
        show(server)
        if (server) void loadModels()
      })
      .catch((err: unknown) => setError({ title: "Couldn't load the settings", message: messageOf(err) }))
      .finally(() => setBusy(null))
  }, [show, loadModels])

  const save = async () => {
    setBusy('saving')
    setError(null)
    try {
      const saved = await request<{ server: Server }>('server', {
        method: 'PUT',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ address, context_length: contextLength ? Number(contextLength) : null }),
      })
      show(saved.server)
      void loadModels()
    } catch (err) {
      setError({ title: "Couldn't save the server", message: messageOf(err) })
    } finally {
      setBusy(null)
    }
  }

  const remove = async () => {
    setBusy('removing')
    setError(null)
    try {
      await request<void>('server', { method: 'DELETE' })
      show(null)
    } catch (err) {
      setError({ title: "Couldn't remove the server", message: messageOf(err) })
    } finally {
      setBusy(null)
    }
  }

  // No page margins: the system's settings column already places it.
  return (
    <Stack gap={4} className="settings">
      <Card>
        <CardHeader
          title="Ollama server"
          description="The agent answers with the models on this server."
          aside={busy !== 'loading' && <Status server={server} answer={answer} />}
          actions={
            server && (
              <Button
                size="sm"
                variant="soft-danger"
                loading={busy === 'removing'}
                disabled={busy !== null}
                onClick={() => void remove()}
              >
                Remove
              </Button>
            )
          }
        />
        <form
          onSubmit={(event) => {
            event.preventDefault()
            void save()
          }}
        >
          <Stack gap={4}>
            {error && <Banner title={error.title}>{error.message}</Banner>}
            <Field
              label="IP or address"
              hint={
                <>
                  The port is <Code>11434</Code> unless you add another. Ollama must listen on the network: start it
                  with <Code>OLLAMA_HOST=0.0.0.0</Code>. It has no password, so keep it on a network you trust.
                </>
              }
            >
              <Input
                mono
                autoComplete="off"
                autoCapitalize="none"
                spellCheck={false}
                placeholder="10.0.0.5"
                value={address}
                disabled={busy !== null}
                onChange={(event) => setAddress(event.target.value)}
              />
            </Field>
            <Field
              label="Context length (optional)"
              hint={
                <>
                  In tokens, for every model. Left empty, the server decides, often on only 4096, which is too small
                  for the agent's instructions and tools. Try <Code>32768</Code>; more takes more memory.
                </>
              }
            >
              <Input
                type="number"
                min={1024}
                step={1}
                placeholder="The server's default"
                value={contextLength}
                disabled={busy !== null}
                onChange={(event) => setContextLength(event.target.value)}
              />
            </Field>
            <div>
              <Button
                type="submit"
                variant="primary"
                loading={busy === 'saving'}
                disabled={busy !== null || !address.trim()}
              >
                {busy === 'saving' ? 'Checking…' : 'Save'}
              </Button>
            </div>
          </Stack>
        </form>
      </Card>
      {server && (
        <Card>
          <CardHeader
            title="Models"
            description="The server's models that can chat."
            actions={
              <Button size="sm" loading={!answer} disabled={!answer} onClick={() => void loadModels()}>
                Refresh
              </Button>
            }
          />
          <Models answer={answer} />
        </Card>
      )}
    </Stack>
  )
}

function Status({ server, answer }: { server: Server | null; answer: Answer }) {
  if (!server) return <Pill dot>Not set</Pill>
  if (!answer) return <Pill dot>Connecting…</Pill>
  if ('error' in answer) {
    return (
      <Pill tone="rose" dot>
        Not reachable
      </Pill>
    )
  }
  return (
    <Pill tone="green" dot>
      Connected
    </Pill>
  )
}

function Models({ answer }: { answer: Answer }) {
  if (!answer) return <p>Asking the server…</p>
  if ('error' in answer) return <Banner title="The server didn't answer">{answer.error}</Banner>
  if (answer.models.length === 0) {
    return (
      <p>
        None yet. Download one on the server, e.g. <Code>ollama pull qwen3</Code>.
      </p>
    )
  }
  return (
    <List>
      {answer.models.map((model) => (
        <ListItem
          key={model.name}
          title={model.name}
          description={[
            model.size,
            model.quantization,
            model.context_window
              ? `${model.context_window.toLocaleString('en')} tokens of context`
              : 'context length known once loaded',
          ]
            .filter(Boolean)
            .join(' · ')}
          meta={
            <>
              {model.vision && <Pill tone="blue">Images</Pill>}{' '}
              {model.tools ? <Pill tone="green">Tools</Pill> : <Pill tone="peach">No tools</Pill>}
            </>
          }
        />
      ))}
    </List>
  )
}
