import { Banner, Card, CardHeader } from '@brxsys/ui-kit'
import { useState } from 'react'
import { FieldRow } from '../../form/FieldRow'
import { KINDS, newRow, ONE_TIME_CODE, savedRow, withKind, type Row } from '../../form/row'
import { IGNORED } from '../../inputs'
import { SAMPLE_KEY } from './samples'

const entered = (name: string, value: string) => newRow({ name, kind: 'totp', value, wasLeft: true })

const newRows = () => [
  newRow({ name: 'otp', kind: 'totp' }),
  entered('valid', SAMPLE_KEY),
  entered('not-a-key', 'not a key!'),
  entered('counter-based', `otpauth://hotp/Example:bot?secret=${SAMPLE_KEY}&counter=0`),
  entered('google-export', 'otpauth-migration://offline?data=CjEKCg'),
  entered('steam', `steam://${SAMPLE_KEY}`),
]

const savedRows = () => {
  const code = savedRow('otp', { id: 'code', kind: 'totp' })
  const text = savedRow('was-text', { id: 'text', kind: 'text', value: 'bot' })
  const secret = savedRow('was-secret', { id: 'secret', kind: 'secret' })
  return [
    code,
    withKind(text, 'totp'),
    { ...withKind(secret, 'totp'), wasLeft: true },
    withKind(savedRow('was-code', { id: 'was-code', kind: 'totp' }), 'secret'),
  ]
}

export function FormPreview() {
  return (
    <>
      <RowsCard title="In the form: new" initial={newRows} />
      <RowsCard title="In the form: editing" initial={savedRows} />
    </>
  )
}

function RowsCard({ title, initial }: { title: string; initial: () => Row[] }) {
  const [rows, setRows] = useState(initial)
  const [error, setError] = useState<string | null>(null)
  return (
    <Card>
      <CardHeader title={title} />
      {error && <Banner title="Couldn't take the file">{error}</Banner>}
      <form
        className="entry-form-fields"
        autoComplete="off"
        {...IGNORED}
        onSubmit={(event) => event.preventDefault()}
      >
        {rows.map((row) => (
          <FieldRow
            key={row.key}
            row={row}
            kinds={[...KINDS, ONE_TIME_CODE]}
            onChange={(change) => setRows((rows) => rows.map((other) => (other.key === row.key ? change(other) : other)))}
            onError={setError}
          />
        ))}
      </form>
    </Card>
  )
}
