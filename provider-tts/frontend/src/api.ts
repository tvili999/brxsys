import { session } from './session'

/** A voice the package offers. Sizes are in bytes. */
export type Voice = {
  id: string
  name: string
  /** Its language and licence. */
  hint: string
  /** A sentence to try it with. */
  sample: string
  download_size: number
  /** The most memory it takes while it's used. */
  memory: number
  status: 'absent' | 'downloading' | 'ready'
  /** While it's downloading. */
  downloaded?: number
  /** Why the last download failed. */
  error?: string
}

async function request(path: string, init: RequestInit = {}): Promise<Response> {
  const response = await session.fetch(path, init)
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as { error?: string } | null
    throw new Error(body?.error ?? `request failed (${response.status})`)
  }
  return response
}

export const listVoices = async () => (await (await request('api/voices')).json()) as Voice[]

export type Action = 'download' | 'cancel' | 'remove'

export async function act(action: Action, id: string): Promise<void> {
  const voice = `api/voices/${encodeURIComponent(id)}`
  if (action === 'download') await request(`${voice}/download`, { method: 'POST' })
  else if (action === 'cancel') await request(`${voice}/download`, { method: 'DELETE' })
  else await request(voice, { method: 'DELETE' })
}

/** The text in that voice, as a WAV file: the way other packages get it. */
export async function speak(voice: string, text: string, signal: AbortSignal): Promise<ArrayBuffer> {
  const response = await request('tts/v1/speak', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ voice, text }),
    signal,
  })
  return response.arrayBuffer()
}
