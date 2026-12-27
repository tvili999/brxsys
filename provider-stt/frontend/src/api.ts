import { session } from './session'

/** A speech recognition model the package offers. Sizes are in bytes. */
export type Model = {
  id: string
  name: string
  /** What it's good for. */
  hint: string
  /** Whether it recognizes speech; the others only help one that does. */
  recognizes: boolean
  download_size: number
  /** The most memory it takes while it's used. */
  memory: number
  /** `unpacking` ends the download. */
  status: 'absent' | 'downloading' | 'unpacking' | 'ready'
  /** While it's downloading. */
  downloaded?: number
  /** Why the last download failed. */
  error?: string
}

async function request(path: string, method = 'GET'): Promise<Response> {
  const response = await session.fetch(path, { method })
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as { error?: string } | null
    throw new Error(body?.error ?? `request failed (${response.status})`)
  }
  return response
}

export const listModels = async () => (await (await request('api/models')).json()) as Model[]

export type Action = 'download' | 'cancel' | 'remove'

export async function act(action: Action, id: string): Promise<void> {
  const model = `api/models/${encodeURIComponent(id)}`
  if (action === 'download') await request(`${model}/download`, 'POST')
  else if (action === 'cancel') await request(`${model}/download`, 'DELETE')
  else await request(model, 'DELETE')
}
