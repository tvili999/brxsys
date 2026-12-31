import { inGroups, type CodeState } from './codeFeed'
import { Countdown } from './Countdown'
import './totp.css'

export function Code({ state }: { state: CodeState }) {
  if (state.status === 'loading') return <span className="bx-spinner" role="status" aria-label="Loading the code" />
  if (state.status === 'failed') return <span className="totp-code totp-code--missing">––– –––</span>
  return (
    <>
      <span className={`totp-code totp-code--${state.status} bx-mono`}>{inGroups(state.code)}</span>
      <Countdown secondsLeft={state.secondsLeft} period={state.period} />
    </>
  )
}
