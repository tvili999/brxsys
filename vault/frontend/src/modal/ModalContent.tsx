import type { Modal } from '@brxsys/client'
import { useEffect, useRef, type ReactNode } from 'react'

/** A modal page's title and content; the modal is named after it and as high as it. */
export function ModalContent({ modal, title, children }: { modal: Modal; title: string; children: ReactNode }) {
  const content = useRef<HTMLDivElement>(null)

  useEffect(() => modal.setTitle(title), [modal, title])

  useEffect(() => {
    const element = content.current
    if (!element) return
    const observer = new ResizeObserver(() => modal.resize(element.getBoundingClientRect().height))
    observer.observe(element)
    return () => observer.disconnect()
  }, [modal])

  return (
    <div ref={content} className="modal-content">
      <h1 className="modal-title">{title}</h1>
      {children}
    </div>
  )
}
