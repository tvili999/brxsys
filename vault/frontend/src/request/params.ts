/** What the agent asks for with the UI `request` (see `backend/src/request.rs`, which checks it). */
export type Params = {
  title: string
  reason?: string
  fields: AskedField[]
  /** A suggestion for a permanent entry. */
  name?: string
  /** Which button is the primary one: `Save…` when it's permanent. */
  keep?: 'temporary' | 'permanent'
}

export type AskedField = {
  name: string
  type: 'text' | 'secret' | 'long_text' | 'file' | 'choice' | 'totp'
  label?: string
  help?: string
  required?: boolean
  default?: string
  options?: string[]
}
