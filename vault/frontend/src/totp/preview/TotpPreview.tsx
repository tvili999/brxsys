import { EntryPreview } from './EntryPreview'
import { FormPreview } from './FormPreview'
import './preview.css'

export function TotpPreview() {
  return (
    <main className="settings totp-preview">
      <EntryPreview />
      <FormPreview />
    </main>
  )
}
