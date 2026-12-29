import { IconButton, Modal } from '@brxsys/ui-kit'
import { X } from '@brxsys/ui-kit/icons'
import type { ReactNode } from 'react'

/** The panel on a phone: a sheet from the bottom. Its content is only there while it's open. */
export function FilesSheet({ open, onClose, title, children }: { open: boolean; onClose: () => void; title: ReactNode; children: ReactNode }) {
  return (
    <Modal
      open={open}
      onClose={onClose}
      className="files-sheet"
      title={
        <span className="files-sheet-title">
          {title}
          <IconButton variant="ghost" icon={<X />} label="Close" onClick={onClose} />
        </span>
      }
    >
      {open && children}
    </Modal>
  )
}
