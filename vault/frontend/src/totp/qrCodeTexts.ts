import { prepareZXingModule, purgeZXingModule, readBarcodes } from 'zxing-wasm/reader'
import wasmUrl from 'zxing-wasm/reader/zxing_reader.wasm?url'

const FROM_THE_VAULT = { locateFile: () => wasmUrl }

export async function qrCodeTexts(pixels: ImageData): Promise<string[]> {
  await loadReader()
  const codes = await readBarcodes(pixels, { formats: ['QRCode'], textMode: 'Plain' })
  return codes.map(({ text }) => text)
}

async function loadReader() {
  try {
    await prepareZXingModule({ overrides: FROM_THE_VAULT, fireImmediately: true })
  } catch (err) {
    purgeZXingModule()
    throw err
  }
}
