/** The JSON Schema of an answer, as the backend let it through (see `output.rs`). */
export type Schema = {
  type: string | string[]
  title?: string
  enum?: unknown[]
  properties?: Record<string, Schema>
  items?: Schema
  [rule: string]: unknown
}

export function misfit(schema: Schema, value: unknown, name?: string): string | null
