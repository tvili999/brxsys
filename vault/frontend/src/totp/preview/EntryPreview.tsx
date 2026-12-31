import { Card, CardHeader, DescriptionList } from '@brxsys/ui-kit'
import { OneTimeCode } from '../OneTimeCode'
import { SAMPLES } from './samples'

export function EntryPreview() {
  return (
    <Card>
      <CardHeader title="In an entry" />
      <DescriptionList
        className="entry-field-list"
        items={SAMPLES.map(({ name, source }) => ({ label: name, value: <OneTimeCode source={source} /> }))}
      />
    </Card>
  )
}
