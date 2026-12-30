import { Container, IconButton, Select, useTheme } from '@brxsys/ui-kit'
import { ChevronLeft, ChevronRight, Moon, Sun } from '@brxsys/ui-kit/icons'
import { PREVIEW_GROUPS, stepFrom, type PreviewState } from './previewStates'

type Props = { state: PreviewState; onSelect: (id: string) => void }

export function PreviewBar({ state, onSelect }: Props) {
  const [theme, setTheme] = useTheme()
  const dark = theme === 'dark'
  return (
    <Container className="login-preview-bar">
      <IconButton
        label="Previous state"
        icon={<ChevronLeft />}
        onClick={() => onSelect(stepFrom(state, -1).id)}
      />
      <Select
        aria-label="State"
        shellClassName="login-preview-select"
        value={state.id}
        onChange={(event) => onSelect(event.target.value)}
      >
        {PREVIEW_GROUPS.map(({ label, states }) => (
          <optgroup key={label} label={label}>
            {states.map(({ id, label }) => (
              <option key={id} value={id}>
                {label}
              </option>
            ))}
          </optgroup>
        ))}
      </Select>
      <IconButton
        label="Next state"
        icon={<ChevronRight />}
        onClick={() => onSelect(stepFrom(state, 1).id)}
      />
      <IconButton
        variant="ghost"
        label={dark ? 'Light theme' : 'Dark theme'}
        icon={dark ? <Sun /> : <Moon />}
        onClick={() => setTheme(dark ? 'light' : 'dark')}
      />
    </Container>
  )
}
