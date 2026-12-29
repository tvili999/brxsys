import type { KeyboardEvent } from 'react'

/** For a form's `onKeyDown`. Escape can also be for the keyboard's own suggestions. */
export const onEscape = (then: () => void) => (event: KeyboardEvent) => {
  if (event.key === 'Escape' && !event.nativeEvent.isComposing) then()
}
