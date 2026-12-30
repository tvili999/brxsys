import { codeInImage, type ImageContent } from '../totp/codeInImage'
import { setupKeyError, setupKeyProblem } from '../totp/setupKey'
import type { Row, RowImage } from './row'

const MESSAGES = {
  'no-image': 'This file isn’t an image that the browser can open',
  'no-qr-code': 'No QR code found: crop the image to the QR code, or type the setup key',
  'other-qr-code': 'The QR code in this image isn’t for one-time codes',
  'several-codes': 'This image has several one-time codes: use an image with only one',
}

const READING_FAILED = 'Couldn’t read the image: try again, or type the setup key'

let nextReading = 0

export async function fillFromImage(
  file: File,
  onChange: (change: (row: Row) => Row) => void,
  read: (file: File) => Promise<ImageContent> = codeInImage,
) {
  const reading = nextReading++
  onChange((row) => ({ ...row, image: { status: 'reading', reading } }))
  const change = await read(file).then(filledWith, (err: unknown) => {
    console.error('couldn’t read the image:', err)
    return failed(READING_FAILED)
  })
  onChange((row) => (row.image.status === 'reading' && row.image.reading === reading ? { ...row, ...change } : row))
}

function filledWith(content: ImageContent): Partial<Row> {
  switch (content.found) {
    case 'code':
      return { value: content.link, shown: false, image: { status: 'read', link: content.link } }
    case 'unsupported-code':
      return failed(setupKeyError(content.link) ?? READING_FAILED)
    default:
      return failed(MESSAGES[content.found])
  }
}

const failed = (problem: string): { image: RowImage } => ({ image: { status: 'failed', problem } })

export function pastedImage(clipboard: Pick<DataTransfer, 'files' | 'getData'>): File | null {
  const isSetupKey = setupKeyProblem(clipboard.getData('text/plain')) === null
  return isSetupKey ? null : (clipboard.files[0] ?? null)
}
