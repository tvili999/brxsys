import { DescriptionList } from '@brxsys/ui-kit'
import type { ReactNode } from 'react'
import type { Schema } from './frame/misfit.js'

/** What the user answered as a plain list, for when the UI can't show it. */
export function AnswerList({ answer, schema }: { answer: unknown; schema?: Schema }) {
  return <div className="ui-answer">{described(answer, schema)}</div>
}

function described(value: unknown, schema?: Schema): ReactNode {
  if (value === null || value === '') return <span className="bx-muted">Empty</span>
  if (typeof value === 'boolean') return value ? 'Yes' : 'No'
  if (Array.isArray(value)) {
    if (value.length === 0) return <span className="bx-muted">None</span>
    return (
      <ol>
        {value.map((item, at) => (
          <li key={at}>{described(item, schema?.items)}</li>
        ))}
      </ol>
    )
  }
  if (typeof value !== 'object') return String(value)
  const fields = Object.entries(value).map(([key, field]) => {
    const rules = schema?.properties?.[key]
    return { label: rules?.title ?? key.replaceAll('_', ' '), value: described(field, rules) }
  })
  return <DescriptionList items={fields} />
}
