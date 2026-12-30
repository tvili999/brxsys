import { failureOf } from './providerFailure'
import type { LeaveForProvider } from './useLogin'

type Started = { url: string }

export function leavingForProvider(start: () => Promise<Started>): LeaveForProvider {
  return async () => {
    try {
      const { url } = await start()
      reloadWhenShownAgain()
      window.location.assign(url)
      return null
    } catch (err) {
      return failureOf(err)
    }
  }
}

function reloadWhenShownAgain() {
  window.addEventListener('pageshow', (event) => {
    if (event.persisted) window.location.reload()
  })
}
