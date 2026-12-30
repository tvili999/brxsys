import { codeInTexts, type FoundCode } from './codeInTexts'
import { imagePixels } from './imagePixels'

export type ImageContent = FoundCode | { found: 'no-image' }

export async function codeInImage(file: File): Promise<ImageContent> {
  const pixels = await imagePixels(file)
  if (!pixels) return { found: 'no-image' }
  const { qrCodeTexts } = await import('./qrCodeTexts')
  return codeInTexts(await qrCodeTexts(pixels))
}
