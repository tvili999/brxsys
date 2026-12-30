import { Button } from '@brxsys/ui-kit'
import { QrCode } from '@brxsys/ui-kit/icons'
import { useRef, type ReactNode } from 'react'
import './setupKeyImage.css'
import { useImageDrop } from './useImageDrop'

export function SetupKeyImage({ onImage, children }: { onImage: (file: File) => void; children: ReactNode }) {
  const { isOver, target } = useImageDrop(onImage)
  const picker = useRef<HTMLInputElement>(null)
  return (
    <div className={isOver ? 'setup-key-image setup-key-image--over' : 'setup-key-image'} {...target}>
      {children}
      <div className="setup-key-image-choice">
        <Button size="sm" icon={<QrCode />} onClick={() => picker.current?.click()}>
          Choose QR image
        </Button>
        <span className="bx-field-hint setup-key-image-hint">or paste or drop one here</span>
      </div>
      <input
        ref={picker}
        type="file"
        accept="image/*"
        hidden
        onChange={(event) => {
          const file = event.target.files?.[0]
          event.target.value = ''
          if (file) onImage(file)
        }}
      />
    </div>
  )
}
