import { Banner, Button, Card, CardHeader, Field, Input, Pill, Select, Stack } from '@brxsys/ui-kit'
import { useCallback, useEffect, useState, type FormEvent } from 'react'
import { api, TIERS, type AutoModel, type Provider, type RouteEntry, type RouteView, type Tier } from './api'
import { TIER_LABELS } from './chat/models'

const message = (err: unknown) => (err instanceof Error ? err.message : String(err))

/** A reset time in the browser's local time, with the day when it isn't today. */
function when(secs: number): string {
  const date = new Date(secs * 1000)
  const time = date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
  return date.toDateString() === new Date().toDateString()
    ? time
    : `${date.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric' })} ${time}`
}

/**
 * The model routes in the agent's settings: ordered lists of provider models that sessions pick
 * like a model. At a usage limit a route stops, and going on with its next entry is chosen here.
 * Then the auto models, which pick one of their routes per request (see the backend's `router.rs`).
 */
export function RoutesCard() {
  const [routes, setRoutes] = useState<RouteView[] | null>(null)
  const [autos, setAutos] = useState<AutoModel[] | null>(null)
  const [providers, setProviders] = useState<Provider[]>([])
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  const load = useCallback(
    () =>
      Promise.all([api.routes(), api.autoModels(), api.providers()]).then(
        ([loaded, loadedAutos, available]) => {
          setRoutes(loaded)
          setAutos(loadedAutos)
          setProviders(available.filter((provider) => provider.id !== 'routes'))
        },
        (err: unknown) => setError(message(err)),
      ),
    [],
  )
  useEffect(() => void load(), [load])
  // Limits come and go with the runs: keep the page current while it's open.
  useEffect(() => {
    const timer = setInterval(() => void load(), 30_000)
    return () => clearInterval(timer)
  }, [load])

  const act = async (action: () => Promise<unknown>) => {
    setBusy(true)
    setError(null)
    try {
      await action()
      await load()
    } catch (err) {
      setError(message(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Card>
      <CardHeader
        title="Model routes"
        description="A route is an ordered list of provider models. Pick it like a model: runs go to its first entry. When that entry's usage limit is reached, every run on the route stops and says so, and you choose here whether to go on with the next entry (which may bill per token and starts with a cold prompt cache)."
      />
      <Stack gap={4}>
        {error && <Banner title="That didn't work">{error}</Banner>}
        {routes?.map((route) => (
          <RouteRow key={route.id} route={route} busy={busy} act={act} />
        ))}
        <NewRoute providers={providers} busy={busy} act={act} />
        <AutoModels autos={autos ?? []} routes={routes ?? []} busy={busy} act={act} />
      </Stack>
    </Card>
  )
}

/** The auto models: each has a route for each tier, and its runs pick one per request. */
function AutoModels({
  autos,
  routes,
  busy,
  act,
}: {
  autos: AutoModel[]
  routes: RouteView[]
  busy: boolean
  act: (action: () => Promise<unknown>) => Promise<void>
}) {
  const [name, setName] = useState('')
  const [tiers, setTiers] = useState<Partial<Record<Tier, number>>>({})
  const routeName = (id: number) => routes.find((route) => route.id === id)?.name ?? `route ${id}`
  const chosen = TIERS.every((tier) => tiers[tier] !== undefined) ? (tiers as Record<Tier, number>) : null
  const ready = name.trim() !== '' && chosen !== null

  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (!ready) return
    void act(async () => {
      await api.createAutoModel({ name: name.trim(), tiers: chosen })
      setName('')
      setTiers({})
    })
  }

  return (
    <Stack gap={3}>
      <div>
        <strong>Auto models</strong>
        <div style={{ opacity: 0.75 }}>
          Pick an auto model like a model: each request goes to one of its routes. A turn plans with the plan route
          until a file is edited in it, then goes on with the implement route; subagents and summaries use the
          implement route. The chat can choose the next request's tier.
        </div>
      </div>
      {autos.map((auto) => (
        <div key={auto.id} style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
          <strong>{auto.name}</strong>
          <span>
            {TIERS.map((tier) => `${TIER_LABELS[tier]}: ${routeName(auto.tiers[tier])}`).join(' · ')}
          </span>
          <Button
            size="sm"
            variant="soft-danger"
            disabled={busy}
            onClick={() => void act(() => api.deleteAutoModel(auto.id))}
          >
            Delete
          </Button>
        </div>
      ))}
      <form onSubmit={submit}>
        <Stack gap={3}>
          <Field label="New auto model" hint="Name it, then pick a route for each tier.">
            <Input value={name} placeholder="e.g. Auto" disabled={busy} onChange={(event) => setName(event.target.value)} />
          </Field>
          {TIERS.map((tier) => (
            <Select
              key={tier}
              aria-label={`${TIER_LABELS[tier]} route`}
              disabled={busy}
              value={tiers[tier] === undefined ? '' : String(tiers[tier])}
              onChange={(event) => {
                const picked = event.target.value ? Number(event.target.value) : undefined
                setTiers((current) => ({ ...current, [tier]: picked }))
              }}
            >
              <option value="">{TIER_LABELS[tier]} route…</option>
              {routes.map((route) => (
                <option key={route.id} value={route.id}>
                  {route.name}
                </option>
              ))}
            </Select>
          ))}
          <div>
            <Button type="submit" variant="primary" disabled={busy || !ready}>
              Create the auto model
            </Button>
          </div>
        </Stack>
      </form>
    </Stack>
  )
}

function RouteRow({
  route,
  busy,
  act,
}: {
  route: RouteView
  busy: boolean
  act: (action: () => Promise<unknown>) => Promise<void>
}) {
  const next = route.entries[route.active + 1]
  const first = route.limits.find((limit) => limit.provider === route.entries[0]?.provider)
  return (
    <Stack gap={2}>
      <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
        <strong>{route.name}</strong>
        {route.stopped ? (
          <Pill tone="rose" dot>
            Stopped
          </Pill>
        ) : route.active > 0 ? (
          <Pill tone="peach" dot>
            On entry {route.active + 1}
          </Pill>
        ) : (
          <Pill tone="green" dot>
            On the first entry
          </Pill>
        )}
        <Button size="sm" variant="soft-danger" disabled={busy} onClick={() => void act(() => api.deleteRoute(route.id))}>
          Delete
        </Button>
      </div>
      <ol style={{ margin: 0, paddingLeft: 20 }}>
        {route.entries.map((entry, index) => (
          <li key={index} style={{ fontWeight: index === route.active ? 600 : 400 }}>
            {entry.provider} / {entry.model}
          </li>
        ))}
      </ol>
      {route.stopped && (
        <Banner title={`Every run on this route is stopped${first ? ` until ${when(first.resets_at)}` : ''}`}>
          {route.stopped}
        </Banner>
      )}
      <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
        {route.stopped && next && (
          <Button variant="primary" disabled={busy} onClick={() => void act(() => api.continueRoute(route.id))}>
            Continue on {next.provider} / {next.model}
          </Button>
        )}
        {(route.stopped || route.active > 0) && (
          <Button disabled={busy} onClick={() => void act(() => api.restartRoute(route.id))}>
            Back to the first entry
          </Button>
        )}
      </div>
    </Stack>
  )
}

function NewRoute({
  providers,
  busy,
  act,
}: {
  providers: Provider[]
  busy: boolean
  act: (action: () => Promise<unknown>) => Promise<void>
}) {
  const [name, setName] = useState('')
  const [entries, setEntries] = useState<(RouteEntry | null)[]>([null, null])
  const choices = providers.flatMap((provider) =>
    provider.models.map((model) => ({ value: JSON.stringify([provider.id, model.id]), label: `${provider.name} / ${model.name}` })),
  )
  const chosen = entries.filter((entry): entry is RouteEntry => entry !== null)
  const ready = name.trim() !== '' && chosen.length > 0

  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (!ready) return
    void act(async () => {
      await api.createRoute({ name: name.trim(), entries: chosen })
      setName('')
      setEntries([null, null])
    })
  }

  return (
    <form onSubmit={submit}>
      <Stack gap={3}>
        <Field label="New route" hint="Name it, then pick its models in the order to use them.">
          <Input value={name} placeholder="e.g. Opus" disabled={busy} onChange={(event) => setName(event.target.value)} />
        </Field>
        {entries.map((entry, index) => (
          <Select
            key={index}
            aria-label={`Entry ${index + 1}`}
            disabled={busy}
            value={entry ? JSON.stringify([entry.provider, entry.model]) : ''}
            onChange={(event) => {
              const picked = event.target.value ? (JSON.parse(event.target.value) as [string, string]) : null
              setEntries((current) =>
                current.map((old, i) => (i === index ? (picked && { provider: picked[0], model: picked[1] }) : old)),
              )
            }}
          >
            <option value="">{index === 0 ? 'First entry…' : `Then entry ${index + 1}…`}</option>
            {choices.map((choice) => (
              <option key={choice.value} value={choice.value}>
                {choice.label}
              </option>
            ))}
          </Select>
        ))}
        <div style={{ display: 'flex', gap: 8 }}>
          {entries.length < 8 && (
            <Button type="button" disabled={busy} onClick={() => setEntries((current) => [...current, null])}>
              Add an entry
            </Button>
          )}
          <Button type="submit" variant="primary" disabled={busy || !ready}>
            Create the route
          </Button>
        </div>
      </Stack>
    </form>
  )
}
