import { Banner, Card, CardHeader, Field, Meter, Pill, Select } from '@brxsys/ui-kit'
import { Info } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useRef, useState } from 'react'
import { api, type SearchSettings } from './api'

/** How often it's read again, in ms: how far the indexing is, and what changed elsewhere. */
const POLL_INDEXING = 1000
const POLL_QUIET = 10_000

const messageOf = (err: unknown) => (err instanceof Error ? err.message : String(err))
const count = (number: number) => number.toLocaleString('en-US')
const valueOf = (model: { provider: string; id: string } | null) => (model ? JSON.stringify([model.provider, model.id]) : '')

/** The settings page `/settings`, which the system shows in the wiki's settings: the model that search by
 * meaning uses. The indexing runs in the backend, so it goes on without this page. */
export function SearchSettingsPage() {
  const [settings, setSettings] = useState<SearchSettings | null>(null)
  const [error, setError] = useState<{ title: string; message: string } | null>(null)
  /** The choice being made, shown until it's in the settings. */
  const [choosing, setChoosing] = useState<string | null>(null)
  // An answer that comes after a newer one is old news.
  const latest = useRef(0)

  const load = useCallback(async () => {
    const request = ++latest.current
    try {
      const now = await api.searchSettings()
      if (request !== latest.current) return
      setSettings(now)
      setError(null)
    } catch (err) {
      if (request === latest.current) setError({ title: "Couldn't load the settings", message: messageOf(err) })
    }
  }, [])

  const indexing = settings !== null && (settings.replacing || settings.done < settings.total) && (settings.model !== null || settings.replacing)
  useEffect(() => void load(), [load])
  useEffect(() => {
    const timer = window.setInterval(() => choosing === null && void load(), indexing ? POLL_INDEXING : POLL_QUIET)
    return () => window.clearInterval(timer)
  }, [load, indexing, choosing])

  const choose = async (value: string) => {
    setChoosing(value)
    try {
      const [provider, id] = value ? (JSON.parse(value) as [string, string]) : []
      await api.chooseModel(provider !== undefined && id !== undefined ? { provider, id } : null)
      await load()
    } catch (err) {
      setError({ title: "The model wasn't changed", message: messageOf(err) })
    }
    setChoosing(null)
  }

  const model = settings?.model ?? null
  const listed = settings?.providers.flatMap((provider) => provider.models.map((offered) => ({ ...offered, provider: provider.id }))) ?? []
  const silent = settings?.providers.filter((provider) => provider.problem !== null) ?? []
  const isListed = model === null || listed.some((offered) => valueOf(offered) === valueOf(model))

  return (
    <div className="wk-settings">
      <Card>
        <CardHeader
          title={
            <>
              Search by meaning
              {settings && <State settings={settings} indexing={indexing} />}
            </>
          }
          description="The wiki finds pages by their words, and by meaning with an embedding model."
        />
        {error && <Banner title={error.title}>{error.message}</Banner>}
        {!settings && !error && (
          <p className="wk-settings-loading" role="status">
            Loading…
          </p>
        )}
        {settings && (
          <>
            {settings.problem && <Banner title={model ? "Search by meaning isn't working" : "Models can't be chosen now"}>{settings.problem} Meanwhile, pages are found by their words.</Banner>}
            {!settings.problem && !listed.length && <HowTo settings={settings} />}
            {!settings.problem && silent.length > 0 && listed.length > 0 && (
              <Banner tone="peach" title="Some models are missing here">
                {silent.map((provider) => provider.problem).join('. ')}.
              </Banner>
            )}
            {(listed.length > 0 || model) && (
              <Field label="Model" hint={model ? "Another model means indexing every page again. Your pages don't change." : 'Choose a model to turn on search by meaning. It then indexes every page once.'}>
                <Select value={choosing ?? valueOf(model)} disabled={choosing !== null} onChange={(event) => void choose(event.target.value)}>
                  <option value="">None: only by words</option>
                  {!isListed && <option value={valueOf(model)}>{`${model.name} · ${model.provider} (not available)`}</option>}
                  {listed.map((offered) => (
                    <option key={valueOf(offered)} value={valueOf(offered)}>{`${offered.name} · ${offered.provider}`}</option>
                  ))}
                </Select>
              </Field>
            )}
            {model && <Progress settings={settings} name={model.name} indexing={indexing} />}
          </>
        )}
      </Card>
    </div>
  )
}

function State({ settings, indexing }: { settings: SearchSettings; indexing: boolean }) {
  if (settings.problem) return <Pill tone="rose" dot>Not working</Pill>
  if (!settings.model) return <Pill>Off</Pill>
  return indexing ? <Pill tone="blue" dot>Indexing</Pill> : <Pill tone="green" dot>Ready</Pill>
}

/** What's needed first, when there's no model to choose. */
function HowTo({ settings }: { settings: SearchSettings }) {
  const { providers } = settings
  const silent = providers.filter((provider) => provider.problem !== null)
  if (!providers.length) {
    return (
      <Banner tone="blue" icon={<Info />} title="No package offers embedding models">
        Install one, such as provider-embeddings, and download a model in its settings. Then choose it here.
      </Banner>
    )
  }
  if (silent.length === providers.length) return <Banner title="The models can't be listed">{silent.map((provider) => provider.problem).join('. ')}.</Banner>
  return (
    <Banner tone="blue" icon={<Info />} title="No model is downloaded yet">
      Download one in the settings of {providers.map((provider) => provider.id).join(' or ')}. Then choose it here.
    </Banner>
  )
}

function Progress({ settings, name, indexing }: { settings: SearchSettings; name: string; indexing: boolean }) {
  const { done, total, replacing, until_then: old } = settings
  return (
    <div className="wk-indexing">
      <div>
        <strong>
          {indexing ? 'Indexing' : 'Indexed'} with {name}
        </strong>
        <span>{indexing ? `${count(done)} of ${count(total)} passages` : `${count(total)} ${total === 1 ? 'passage' : 'passages'}`}</span>
      </div>
      {indexing && <Meter value={total ? done / total : 0} label="Indexed passages" />}
      {indexing && <div>{replacing ? (old ? `Until it's done, search keeps using ${old.name}.` : "Until it's done, search finds pages by their words.") : 'What changed is found by its words already.'}</div>}
    </div>
  )
}
