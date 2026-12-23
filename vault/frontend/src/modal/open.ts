import { session } from '../session'

/**
 * What the modal pages are opened with and close with, by their path. They have no values in them:
 * the data and the result go through the chat's page and the shell. Any package can open the pages
 * with any data, so they don't trust it.
 */
export type ModalPages = {
  /** Asks for a name for an entry that isn't saved yet; `taken` when saving it as `name` failed. */
  name: { data: { name: string; taken?: boolean }; result: { name: string } }
  /** Keeps a temporary entry; `id` in the result is the ordinary one's. */
  keep: { data: { id: string }; result: { status: 'kept'; id: string; name: string } | { status: 'gone' } }
  /** Deletes a temporary entry. */
  delete: { data: { id: string }; result: { status: 'deleted' | 'gone' } }
}

/**
 * Opens one of the vault's modal pages from a UI in the chat, and gives what it closed with, or
 * null when the user dismissed it. Then `button`, which opened it, has the focus again. Rejects when
 * the shell doesn't open it.
 */
export async function openPage<P extends keyof ModalPages>(
  page: P,
  data: ModalPages[P]['data'],
  button: HTMLElement | null,
): Promise<ModalPages[P]['result'] | null> {
  const { result } = await session.openModal(page, { size: 'small', data })
  // The shell gives the focus back to this page's frame; Safari doesn't focus a button on a click, so
  // the frame alone may not know where it was.
  button?.focus()
  return (result as ModalPages[P]['result'] | undefined) ?? null
}
