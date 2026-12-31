import { IconButton } from '@brxsys/ui-kit'
import { Star } from '@brxsys/ui-kit/icons'
import type { Ref } from 'react'

export function StarButton({ isOn, name, onToggle, ref }: { isOn: boolean; name: string; onToggle: () => void; ref?: Ref<HTMLButtonElement> }) {
  return (
    <IconButton
      ref={ref}
      className="star"
      variant="ghost"
      icon={<Star />}
      label={isOn ? `Remove ${name} from your projects` : `Add ${name} to your projects`}
      onClick={onToggle}
    />
  )
}
