import { useEffect, useState, type ClipboardEvent, type DragEvent } from 'react'
import { pastedImage } from './imageFill'

const hasFiles = (data: DataTransfer | null) => data?.types.includes('Files') ?? false

function refuseFilesBesideTheField(event: globalThis.DragEvent) {
  if (event.defaultPrevented || !event.dataTransfer || !hasFiles(event.dataTransfer)) return
  event.preventDefault()
  event.dataTransfer.dropEffect = 'none'
}

export function useImageDrop(onImage: (file: File) => void) {
  const [isOver, setIsOver] = useState(false)

  useEffect(() => {
    document.addEventListener('dragover', refuseFilesBesideTheField)
    return () => document.removeEventListener('dragover', refuseFilesBesideTheField)
  }, [])

  return {
    isOver,
    target: {
      onDragOver: (event: DragEvent) => {
        if (!hasFiles(event.dataTransfer)) return
        event.preventDefault()
        event.dataTransfer.dropEffect = 'copy'
        setIsOver(true)
      },
      onDragLeave: (event: DragEvent) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setIsOver(false)
      },
      onDrop: (event: DragEvent) => {
        setIsOver(false)
        if (!hasFiles(event.dataTransfer)) return
        event.preventDefault()
        const file = event.dataTransfer.files[0]
        if (file) onImage(file)
      },
      onPaste: (event: ClipboardEvent) => {
        const image = pastedImage(event.clipboardData)
        if (!image) return
        event.preventDefault()
        onImage(image)
      },
    },
  }
}
