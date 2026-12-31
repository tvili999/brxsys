import { fields, Nonsense, readError, readFiles, readProvider, readReview, webAddress, type Files, type Provider, type Review } from './contract'

/** A call that isn't only reading. */
export type Change = { method: 'POST' | 'PUT' | 'DELETE'; body?: unknown }

/** What opening an address needs of the system. */
export type System = {
  /** The names of the packages that are review providers. Null when nobody is signed in. */
  providers: () => Promise<string[] | null>
  /** Asks a package as the signed-in user. */
  ask: (pkg: string, path: string, timeoutMs: number, change?: Change, signal?: AbortSignal) => Promise<Response>
}

/** A provider's package, and what it says it is. */
export type Known = Provider & { pkg: string }

export type Problem =
  | { kind: 'signed-out' }
  /** The value isn't an address at all. */
  | { kind: 'not-an-address' }
  | { kind: 'no-provider'; host: string; silent: string[] }
  /** The provider doesn't take the address for one of a merge request. */
  | { kind: 'not-a-review'; said: string }
  | { kind: 'missing'; said: string }
  | { kind: 'unreachable'; said: string }
  | { kind: 'refused'; said: string }
  | { kind: 'outdated'; said: string }

export type Outcome =
  | { state: 'ready'; provider: Known; review: Review; files: Files }
  /** `page` is where the user connects an account. */
  | { state: 'connect'; provider: Known; page: string }
  | { state: 'failed'; problem: Problem }

/** The contract's limits. */
export const TIMEOUT_MS = 60_000
const PROVIDER_TIMEOUT_MS = 10_000

/** A longer address may not fit in a request. */
const LONGEST_ADDRESS = 2000

/** The address, when a provider can be asked for it. */
export function askableAddress(value: string): URL | null {
  const address = webAddress(value)
  return address && address.href.length <= LONGEST_ADDRESS ? address : null
}

/** The address as it fits in a message. */
export const shortAddress = (value: string) => (value.length > 200 ? `${value.slice(0, 200)}…` : value)

/** How much of the address the provider's fits, or 0 when it isn't the provider's. */
function fit(address: URL, provider: Provider): number {
  return Math.max(0, ...provider.addresses.map((prefix) => fitOf(address, prefix)))
}

export function fitOf(address: URL, prefix: string): number {
  const start = webAddress(prefix)
  if (!start || start.origin !== address.origin) return 0
  const path = start.pathname.replace(/\/*$/, '/')
  return `${address.pathname}/`.startsWith(path) ? path.length : 0
}

/** Which provider the address belongs to: the one whose own fits the most of it. */
export function chooseProvider(address: URL, providers: Known[]): Known | null {
  let best: Known | null = null
  let most = 0
  for (const provider of [...providers].sort((a, b) => (a.pkg < b.pkg ? -1 : 1))) {
    const length = fit(address, provider)
    if (length > most) [best, most] = [provider, length]
  }
  return best
}

/** Thrown to end the opening with that outcome. */
class Ended {
  readonly outcome: Outcome
  constructor(outcome: Outcome) {
    this.outcome = outcome
  }
}

const failed = (problem: Problem) => new Ended({ state: 'failed', problem })

/** Opens the merge request at the address. Never throws. */
export async function openReview(system: System, value: string): Promise<Outcome> {
  try {
    const { provider, review } = await findReview(system, value)
    const path = `files?url=${encodeURIComponent(value.trim())}&version=${encodeURIComponent(review.version)}`
    const files = await askProvider(system, provider, path, readFiles)
    // A new version may have come in between.
    return { state: 'ready', provider, review: { ...review, version: files.version }, files }
  } catch (err) {
    return outcomeOf(err)
  }
}

/** Only the merge request itself, to see whether it changed. Null when that didn't work. */
export async function askAgain(system: System, provider: Known, value: string): Promise<Review | null> {
  return askReview(system, provider, value).catch(() => null)
}

function outcomeOf(err: unknown): Outcome {
  if (err instanceof Ended) return err.outcome
  return { state: 'failed', problem: { kind: 'unreachable', said: 'brxsys doesn’t answer.' } }
}

export async function askWhatItIs(system: System, pkg: string): Promise<Known | null> {
  try {
    const response = await system.ask(pkg, '/review/v1/provider', PROVIDER_TIMEOUT_MS)
    return response.ok ? { ...readProvider(await response.json()), pkg } : null
  } catch {
    return null
  }
}

export type Trouble = { kind: 'connect'; provider: Known; page: string } | { kind: 'missing' | 'unreachable' | 'refused' | 'outdated'; said: string }

export type Answer<T> = { ok: true; value: T } | { ok: false; trouble: Trouble }

export async function askFor<T>(system: System, provider: Known, path: string, read: (data: unknown) => T, signal: AbortSignal): Promise<Answer<T>> {
  try {
    return { ok: true, value: await askProvider(system, provider, path, read, signal) }
  } catch (err) {
    return { ok: false, trouble: troubleOf(outcomeOf(err)) }
  }
}

function troubleOf(outcome: Outcome): Trouble {
  if (outcome.state === 'connect') return { kind: 'connect', provider: outcome.provider, page: outcome.page }
  const problem = outcome.state === 'failed' ? outcome.problem : null
  if (problem?.kind === 'missing' || problem?.kind === 'unreachable' || problem?.kind === 'outdated') return { kind: problem.kind, said: problem.said }
  return { kind: 'refused', said: problem && 'said' in problem ? problem.said : '' }
}

export type Found = { ok: true; provider: Known } | { ok: false; problem: Problem }

export async function findProvider(system: System, value: string): Promise<Found> {
  try {
    return { ok: true, provider: await providerOf(system, value) }
  } catch (err) {
    const outcome = outcomeOf(err)
    if (outcome.state !== 'failed') throw err
    return { ok: false, problem: outcome.problem }
  }
}

async function findReview(system: System, value: string) {
  const provider = await providerOf(system, value)
  return { provider, review: await askReview(system, provider, value) }
}

async function providerOf(system: System, value: string): Promise<Known> {
  const address = askableAddress(value)
  if (!address) throw failed({ kind: 'not-an-address' })
  const packages = await system.providers()
  if (!packages) throw failed({ kind: 'signed-out' })
  const silent: string[] = []
  const asked = packages.map(async (pkg): Promise<Known[]> => {
    const known = await askWhatItIs(system, pkg)
    if (known) return [known]
    silent.push(pkg)
    return []
  })
  const provider = chooseProvider(address, (await Promise.all(asked)).flat())
  if (!provider) throw failed({ kind: 'no-provider', host: address.host, silent: silent.sort() })
  return provider
}

const askReview = (system: System, provider: Known, value: string) =>
  askProvider(system, provider, `review?url=${encodeURIComponent(value.trim())}`, readReview)

async function askProvider<T>(system: System, provider: Known, path: string, read: (data: unknown) => T, signal?: AbortSignal): Promise<T> {
  const { pkg } = provider
  let response: Response
  let data: unknown
  try {
    response = await system.ask(pkg, `/review/v1/${path}`, TIMEOUT_MS, undefined, signal)
    data = await response.json()
  } catch (err) {
    // Not JSON is the system answering for a package that's stopped, or something in between.
    const said = err instanceof SyntaxError ? `${pkg} didn’t answer as a provider does.` : `${pkg} doesn’t answer.`
    throw failed({ kind: 'unreachable', said })
  }
  try {
    if (response.ok) return read(data)
    const { error: said, connect } = readError(pkg, data)
    if (connect) throw new Ended({ state: 'connect', provider, page: connect })
    throw failed({ kind: fields(data).outdated === true ? 'outdated' : kindOf(response.status), said })
  } catch (err) {
    if (err instanceof Nonsense) throw failed({ kind: 'unreachable', said: `${pkg} didn’t answer as a provider does.` })
    throw err
  }
}

function kindOf(status: number) {
  if (status === 404) return 'missing'
  if (status === 400) return 'not-a-review'
  return status >= 502 && status <= 504 ? 'unreachable' : 'refused'
}
