import type { UiDisplay } from '@brxsys/client'
import { cx, IconButton } from '@brxsys/ui-kit'
import { Check, Copy } from '@brxsys/ui-kit/icons'
import { useCallback } from 'react'
import { errorMessage, oneTimeCode } from '../api'
import { Code } from '../totp/Code'
import { useOneTimeCode } from '../totp/useOneTimeCode'

export function ShownCode({
  path,
  fieldId,
  name,
  display,
  onGone,
}: {
  path: string
  fieldId: string
  name: string
  display: UiDisplay
  onGone: () => void
}) {
  const load = useCallback(() => oneTimeCode(path, fieldId), [path, fieldId])
  const { state, isCopied, copyProblem, copy } = useOneTimeCode(load, onGone)
  const problem = state.status === 'failed' ? `Couldn’t load the code: ${errorMessage(state.error)}` : copyProblem

  return (
    <span className={cx('show-field show-field--code', display === 'inline' && 'show-field--inline')}>
      {state.status !== 'failed' && (
        <span className="show-value show-code">
          <Code state={state} />
        </span>
      )}
      {problem !== null && (
        <span className="show-value show-error" role="alert" title={problem}>
          {problem}
        </span>
      )}
      <span className="show-buttons">
        <IconButton
          size="sm"
          variant="ghost"
          label={`Copy ${name}`}
          icon={isCopied ? <Check /> : <Copy />}
          aria-disabled={state.status !== 'current'}
          onClick={copy}
        />
      </span>
      <span className="bx-visually-hidden" role="status">
        {isCopied ? 'Copied' : ''}
      </span>
    </span>
  )
}
