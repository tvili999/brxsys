import { Button, IconButton } from '@brxsys/ui-kit'
import { Check, Copy, Eye, EyeOff } from '@brxsys/ui-kit/icons'
import { useRef } from 'react'
import { errorMessage, type IssuedCode } from '../api'
import { Code } from './Code'
import './totp.css'
import { useOneTimeCode } from './useOneTimeCode'
import { useSetupKey } from './useSetupKey'

type CodeSource = { code: () => Promise<IssuedCode>; setupKey: () => Promise<string> }

export function OneTimeCode({ source, onGone }: { source: CodeSource; onGone?: () => void }) {
  const code = useOneTimeCode(source.code, onGone)
  const key = useSetupKey(source.setupKey, onGone)
  const { state } = code
  const { setupKey } = key
  const copyProblem = code.copyProblem ?? key.copyProblem
  const copyButton = useRef<HTMLButtonElement>(null)

  const retry = () => {
    copyButton.current?.focus()
    code.retry()
  }

  return (
    <div className="totp">
      <div className="totp-line">
        <Code state={state} />
        <IconButton
          ref={copyButton}
          size="sm"
          variant="ghost"
          label="Copy code"
          icon={code.isCopied ? <Check /> : <Copy />}
          aria-disabled={state.status !== 'current'}
          onClick={code.copy}
        />
      </div>
      {state.status === 'failed' && (
        <div className="totp-line">
          <span className="totp-error" role="alert">
            Couldn’t load the code: {errorMessage(state.error)}
          </span>
          <Button size="sm" onClick={retry}>
            Try again
          </Button>
        </div>
      )}
      <Button
        size="sm"
        variant="ghost"
        icon={<SetupKeyIcon status={setupKey.status} />}
        aria-busy={setupKey.status === 'loading' || undefined}
        onClick={key.toggle}
      >
        {setupKey.status === 'shown' ? 'Hide setup key' : 'Show setup key'}
      </Button>
      {setupKey.status === 'shown' && (
        <div className="totp-line">
          <span className="totp-key bx-mono">{setupKey.key}</span>
          <IconButton
            size="sm"
            variant="ghost"
            label="Copy setup key"
            icon={key.isCopied ? <Check /> : <Copy />}
            onClick={key.copy}
          />
        </div>
      )}
      {setupKey.status === 'failed' && (
        <span className="totp-error" role="alert">
          Couldn’t load the setup key: {setupKey.reason}
        </span>
      )}
      {copyProblem && (
        <span className="totp-error" role="alert">
          {copyProblem}
        </span>
      )}
      <span className="bx-visually-hidden" role="status">
        {code.isCopied || key.isCopied ? 'Copied' : ''}
      </span>
    </div>
  )
}

function SetupKeyIcon({ status }: { status: 'hidden' | 'loading' | 'shown' | 'failed' }) {
  if (status === 'loading') return <span className="bx-spinner" aria-hidden />
  return status === 'shown' ? <EyeOff /> : <Eye />
}
