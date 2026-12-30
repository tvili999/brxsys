const MOST_PIXELS_EVERY_BROWSER_DRAWS = 4096 * 4096

export async function imagePixels(file: Blob): Promise<ImageData | null> {
  const url = URL.createObjectURL(file)
  try {
    const image = new Image()
    image.src = url
    const isImage = await image.decode().then(
      () => image.naturalWidth > 0 && image.naturalHeight > 0,
      () => false,
    )
    return isImage ? drawOnWhite(image) : null
  } finally {
    URL.revokeObjectURL(url)
  }
}

function drawOnWhite(image: HTMLImageElement): ImageData {
  const { naturalWidth, naturalHeight } = image
  const scale = Math.min(1, Math.sqrt(MOST_PIXELS_EVERY_BROWSER_DRAWS / (naturalWidth * naturalHeight)))
  const canvas = document.createElement('canvas')
  canvas.width = Math.max(1, Math.floor(naturalWidth * scale))
  canvas.height = Math.max(1, Math.floor(naturalHeight * scale))
  const context = canvas.getContext('2d', { willReadFrequently: true })
  if (!context) throw new Error('the browser can’t draw the image')
  context.fillStyle = 'white'
  context.fillRect(0, 0, canvas.width, canvas.height)
  context.imageSmoothingQuality = 'high'
  context.drawImage(image, 0, 0, canvas.width, canvas.height)
  return context.getImageData(0, 0, canvas.width, canvas.height)
}
