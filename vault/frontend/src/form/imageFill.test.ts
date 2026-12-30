import { afterEach, expect, it, vi } from 'vitest'
import type { ImageContent } from '../totp/codeInImage'
import { fillFromImage, pastedImage } from './imageFill'
import { newRow, NO_IMAGE, rowProblem, withKind, type Row } from './row'
import { rowMessage } from './rowMessage'

const KEY = 'JBSWY3DPEHPK3PXP'
const LINK = `otpauth://totp/Example:bot?secret=${KEY}&issuer=Example`
const OTHER_LINK = `otpauth://totp/admin?secret=${KEY}`
const image = new File(['pixels'], 'code.png', { type: 'image/png' })

afterEach(() => vi.restoreAllMocks())

function form(row: Partial<Row> = {}) {
  let current = newRow({ kind: 'totp', ...row })
  const onChange = (change: (row: Row) => Row) => {
    current = change(current)
  }
  const choose = (content: ImageContent) => fillFromImage(image, onChange, () => Promise.resolve(content))
  const startReading = () => {
    let finish: (content: ImageContent) => void
    const isDone = fillFromImage(image, onChange, () => new Promise((resolve) => (finish = resolve)))
    return (content: ImageContent) => {
      finish(content)
      return isDone
    }
  }
  return { row: () => current, onChange, choose, startReading }
}

it('fills in the link, hidden, and says whose it is', async () => {
  const { row, choose } = form({ value: 'old', shown: true, wasLeft: true })
  await choose({ found: 'code', link: LINK })
  expect(row()).toMatchObject({ value: LINK, shown: false })
  expect(rowMessage(row())).toEqual({ kind: 'news', text: 'QR code read: Example (bot)' })
  await choose({ found: 'code', link: OTHER_LINK })
  expect(rowMessage(row())).toEqual({ kind: 'news', text: 'QR code read: admin' })
  await choose({ found: 'code', link: `otpauth://totp?secret=${KEY}` })
  expect(rowMessage(row())?.text).toBe('QR code read. It doesn’t say whose code it is.')
})

it('says why an image was no use, and keeps what was in the field', async () => {
  const { row, choose } = form({ value: KEY })
  for (const [content, text] of [
    [{ found: 'no-image' }, 'This file isn’t an image that the browser can open'],
    [{ found: 'no-qr-code' }, 'No QR code found: crop the image to the QR code, or type the setup key'],
    [{ found: 'other-qr-code' }, 'The QR code in this image isn’t for one-time codes'],
    [{ found: 'several-codes' }, 'This image has several one-time codes: use an image with only one'],
    [{ found: 'unsupported-code', link: `steam://${KEY}` }, 'Steam’s codes aren’t supported'],
  ] satisfies [ImageContent, string][]) {
    await choose(content)
    expect(rowMessage(row())).toEqual({ kind: 'problem', text })
    expect(row().value).toBe(KEY)
  }
})

it('says when the image could not be read', async () => {
  const log = vi.spyOn(console, 'error').mockImplementation(() => {})
  const { row, onChange } = form()
  await fillFromImage(image, onChange, () => Promise.reject(new Error('offline')))
  expect(rowMessage(row())).toEqual({ kind: 'problem', text: 'Couldn’t read the image: try again, or type the setup key' })
  expect(log).toHaveBeenCalledOnce()
})

it('cannot be saved while an image is being read', async () => {
  const { row, startReading } = form({ value: KEY })
  const finish = startReading()
  expect(rowMessage(row())).toEqual({ kind: 'news', text: 'Reading the image…' })
  expect(rowProblem(row())).toBe('Reading the image…')
  await finish({ found: 'code', link: LINK })
  expect(rowProblem(row())).toBeNull()
})

it('takes the newest image, whichever is read first', async () => {
  const { row, startReading } = form()
  const finishFirst = startReading()
  const finishSecond = startReading()
  await finishFirst({ found: 'code', link: OTHER_LINK })
  expect(row()).toMatchObject({ value: '', image: { status: 'reading' } })
  await finishSecond({ found: 'code', link: LINK })
  expect(row().value).toBe(LINK)

  const late = form()
  const finishLate = late.startReading()
  await late.choose({ found: 'code', link: LINK })
  await finishLate({ found: 'code', link: OTHER_LINK })
  expect(late.row().value).toBe(LINK)
})

it('never replaces what was typed or chosen while the image was read', async () => {
  const typed = form()
  const finishTyped = typed.startReading()
  typed.onChange((row) => ({ ...row, value: KEY, image: NO_IMAGE }))
  await finishTyped({ found: 'code', link: LINK })
  expect(typed.row().value).toBe(KEY)

  const switched = form()
  const finishSwitched = switched.startReading()
  switched.onChange((row) => withKind(row, 'text'))
  await finishSwitched({ found: 'code', link: LINK })
  expect(switched.row()).toMatchObject({ kind: 'text', value: '', image: NO_IMAGE })
})

it('takes a pasted image, unless a setup key is pasted with it', () => {
  const clipboard = (files: File[], text: string) => ({ files: files as unknown as FileList, getData: () => text })
  expect(pastedImage(clipboard([image], ''))).toBe(image)
  expect(pastedImage(clipboard([image], 'code.png'))).toBe(image)
  expect(pastedImage(clipboard([image], KEY))).toBeNull()
  expect(pastedImage(clipboard([], 'not a key!'))).toBeNull()
})
