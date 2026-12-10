import { Banner, Button, Card, CardHeader, Code, Field, Input, Pill, Stack } from '@brxsys/ui-kit'
import { useCallback, useEffect, useState } from 'react'
import { session } from './session'

type Account = { has_key: boolean }

/** Where the Claude Console keeps API keys and spend limits. */
const KEYS_URL = 'https://platform.claude.com/keys/api-keys'
const LIMITS_URL = 'https://platform.claude.com/spending/spend-limits'

async function request<T>(init?: RequestInit): Promise<T> {
  const response = await session.fetch('api/account', init)
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as { error?: string } | null
    throw new Error(body?.error ?? `request failed (${response.status})`)
  }
  return (response.status === 204 ? undefined : await response.json()) as T
}

/** The provider has only a settings page (`/settings`), which the system shows in its settings:
 * the Anthropic API key it answers with. The key is never shown again once it's kept. */
export default function App() {
  const [account, setAccount] = useState<Account | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [key, setKey] = useState('')
  const [busy, setBusy] = useState<'saving' | 'removing' | null>(null)

  const load = useCallback(
    () =>
      request<Account>().then(setAccount, (err: unknown) =>
        setError(err instanceof Error ? err.message : String(err)),
      ),
    [],
  )
  useEffect(() => void load(), [load])

  const change = async (kind: 'saving' | 'removing', init: RequestInit) => {
    setBusy(kind)
    setError(null)
    try {
      await request<void>(init)
      setKey('')
      await load()
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setBusy(null)
    }
  }

  // No page margins: the system's settings column already places it.
  return (
    <div className="settings">
      <Card>
        <CardHeader
          title="API key"
          description={
            <>
              Answers are billed per token. Set a{' '}
              <a href={LIMITS_URL} target="_blank" rel="noreferrer">
                spend limit
              </a>{' '}
              in the Claude Console to cap what the agent can spend.
            </>
          }
          aside={
            account &&
            (account.has_key ? (
              <Pill tone="green" dot>
                Key set
              </Pill>
            ) : (
              <Pill dot>No key</Pill>
            ))
          }
          actions={
            account?.has_key && (
              <Button
                size="sm"
                variant="soft-danger"
                loading={busy === 'removing'}
                disabled={busy !== null}
                onClick={() => void change('removing', { method: 'DELETE' })}
              >
                Remove
              </Button>
            )
          }
        />
        <form
          onSubmit={(event) => {
            event.preventDefault()
            void change('saving', {
              method: 'PUT',
              headers: { 'content-type': 'application/json' },
              body: JSON.stringify({ key: key.trim() }),
            })
          }}
        >
          <Stack gap={4}>
            {error && <Banner title="Couldn't save the key">{error}</Banner>}
            <Field
              label={account?.has_key ? 'Replace the key' : 'Key'}
              hint={
                <>
                  Create one under{' '}
                  <a href={KEYS_URL} target="_blank" rel="noreferrer">
                    API keys
                  </a>{' '}
                  in the Claude Console and paste it here (it starts with <Code>sk-ant-</Code>). It's checked
                  before it's kept, without spending tokens.
                </>
              }
            >
              <Input
                type="password"
                mono
                autoComplete="off"
                placeholder="sk-ant-…"
                value={key}
                disabled={busy !== null}
                onChange={(event) => setKey(event.target.value)}
              />
            </Field>
            <div>
              <Button type="submit" variant="primary" loading={busy === 'saving'} disabled={busy !== null || !key.trim()}>
                {busy === 'saving' ? 'Checking…' : 'Save'}
              </Button>
            </div>
          </Stack>
        </form>
      </Card>
    </div>
  )
}
