import { createSession, type Grant } from '@brxsys/client'
import { PROVIDER_LABEL } from './contract'
import type { System } from './open'
import { LOOKUP_LABEL, type TaskSource } from './tasks'

/** This page's session: the signed-in user's token, from the frame embedding the page. */
export const session = createSession()

export function signedInUser(): number {
  const state = session.getState()
  return state.status === 'ready' ? state.grant.user.id : 0
}

/** Gives the provider's page its token, when it's shown to connect an account. */
export const frameHost = session.frameHost()

/** The user's tokens for the providers' packages, while they last. */
const grants = new Map<string, { token: string; until: number }>()
/** A token isn't used in its last moments. */
const MARGIN_MS = 30_000

async function tokenFor(pkg: string): Promise<string> {
  const known = grants.get(pkg)
  if (known && known.until > Date.now()) return known.token
  const response = await session.fetch('/api/auth/package-token', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ package: pkg }),
  })
  if (!response.ok) throw new Error(`no token for ${pkg}: ${response.status}`)
  const { token, expires_in } = (await response.json()) as Grant
  grants.set(pkg, { token, until: Date.now() + expires_in * 1000 - MARGIN_MS })
  return token
}

async function packagesWith(label: string): Promise<string[] | null> {
  if (!(await session.token())) return null
  const response = await session.fetch(`/api/packages?label=${encodeURIComponent(label)}`)
  if (!response.ok) throw new Error(`the packages can't be listed: ${response.status}`)
  return ((await response.json()) as { name: string }[]).map(({ name }) => name)
}

/** The system, asked from the browser: the providers answer only the user's own calls. */
export const system: System = {
  providers: () => packagesWith(PROVIDER_LABEL),
  async ask(pkg, path, timeoutMs, change, given) {
    const late = AbortSignal.timeout(timeoutMs)
    const signal = given ? AbortSignal.any([late, given]) : late
    const ask = async () => {
      const headers = new Headers({ Authorization: `Bearer ${await tokenFor(pkg)}` })
      if (change?.body !== undefined) headers.set('Content-Type', 'application/json')
      return fetch(`/pkg/${pkg}${path}`, { method: change?.method, headers, signal, body: JSON.stringify(change?.body) })
    }
    const response = await ask()
    if (response.status !== 401) return response
    // The token ended early, e.g. because the system restarted: once more with a new one. The
    // system refused it, so the call didn't get to the provider.
    grants.delete(pkg)
    return ask()
  },
}

export const taskSource: TaskSource = { lookups: () => packagesWith(LOOKUP_LABEL), ask: system.ask }
