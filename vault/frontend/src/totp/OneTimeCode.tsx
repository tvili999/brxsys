import { Button, IconButton } from '@brxsys/ui-kit'
import { Check, Copy, Eye, EyeOff } from '@brxsys/ui-kit/icons'
import { useRef } from 'react'
import { errorMessage } from '../api'
import { inGroups, type CodeState } from './codeFeed'
import { Countdown } from './Countdown'
import './totp.css'
import { useOneTimeCode, type CodeSource } from './useOneTimeCode'

export function OneTimeCode({ source, onGone }: { source: CodeSource; onGone?: () => void }) {
  const vm = useOneTimeCode(source, onGone)
  const { state, setupKey } = vm
  const copyButton = useRef<HTMLButtonElement>(null)

  const retry = () => {
    copyButton.current?.focus()
    vm.retry()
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
          icon={vm.isCodeCopied ? <Check /> : <Copy />}
          aria-disabled={state.status !== 'current'}
          onClick={vm.copyCode}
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
        onClick={vm.toggleSetupKey}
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
            icon={vm.isKeyCopied ? <Check /> : <Copy />}
            onClick={vm.copySetupKey}
          />
        </div>
      )}
      {setupKey.status === 'failed' && (
        <span className="totp-error" role="alert">
          Couldn’t load the setup key: {setupKey.reason}
        </span>
      )}
      {vm.copyProblem && (
        <span className="totp-error" role="alert">
          {vm.copyProblem}
        </span>
      )}
      <span className="bx-visually-hidden" role="status">
        {vm.isCodeCopied || vm.isKeyCopied ? 'Copied' : ''}
      </span>
    </div>
  )
}

function Code({ state }: { state: CodeState }) {
  if (state.status === 'loading') return <span className="bx-spinner" role="status" aria-label="Loading the code" />
  if (state.status === 'failed') return <span className="totp-code totp-code--missing">––– –––</span>
  return (
    <>
      <span className={`totp-code totp-code--${state.status} bx-mono`}>{inGroups(state.code)}</span>
      <Countdown secondsLeft={state.secondsLeft} period={state.period} />
    </>
  )
}

function SetupKeyIcon({ status }: { status: 'hidden' | 'loading' | 'shown' | 'failed' }) {
  if (status === 'loading') return <span className="bx-spinner" aria-hidden />
  return status === 'shown' ? <EyeOff /> : <Eye />
}
