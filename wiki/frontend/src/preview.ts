import { previewFiles } from '@brxsys/client'
import { fileHref } from './links'
import { session } from './session'

/** The preview being opened or shown, so a double click doesn't stack a second viewer on it. */
let opening: Promise<void> | null = null

/** Opens a file in the file viewer (a shell modal), which streams it. Call it from a click. */
export function openFile(id: number, name: string, contentType?: string) {
  if (opening) return
  // On the system's origin, as the viewer takes it: /pkg/<this package>/api/files/<id>.
  const src = new URL(fileHref(id), document.baseURI).pathname
  opening = previewFiles(session, [{ src, name: name.trim() || `file ${id}`, contentType }])
    .catch((err) => console.error('couldn’t open the file', err))
    .finally(() => {
      opening = null
    })
}
