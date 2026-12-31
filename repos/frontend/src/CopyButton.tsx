import { copyText, IconButton } from '@brxsys/ui-kit'
import { Check, Copy } from '@brxsys/ui-kit/icons'
import { useEffect, useState } from 'react'

const SAYS_COPIED_MS = 1500

export function CopyButton({ text, label, className }: { text: string; label: string; className?: string }) {
  const [copied, setCopied] = useState(false)
  useEffect(() => {
    if (!copied) return
    const timer = setTimeout(() => setCopied(false), SAYS_COPIED_MS)
    return () => clearTimeout(timer)
  }, [copied])
  return (
    <IconButton
      size="sm"
      variant="ghost"
      className={className}
      icon={copied ? <Check /> : <Copy />}
      label={copied ? 'Copied' : label}
      onClick={async () => setCopied(await copyText(text))}
    />
  )
}
