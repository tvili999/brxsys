/** How long a UI gets to start, in ms. Slow phones need a while for a big one. */
const START_MS = 20_000
/** An error this soon after it started is part of starting; a later one comes from using it. */
const SETTLE_MS = 1_000
/** How high the frame may get, in px: what the chat gives a UI, less the bar above it. A higher one scrolls. */
const MAX_HEIGHT = 1_150
/** How much of an error that comes from using it is kept. */
const MAX_ERROR_CHARS = 1_000

type Listeners = {
  onStarted: () => void
  onHeight: (height: number) => void
  /** Called at most once. */
  onBroken: (error: string) => void
  /** An error after it started, which comes from using it. */
  onError: (error: string) => void
}

/**
 * Follows a generated UI by the messages of its frame. They come from code that isn't trusted, so
 * they can only do what's here: set the height, and have the UI written again when it doesn't start.
 */
export function watchStart({ onStarted, onHeight, onBroken, onError }: Listeners) {
  let phase: 'starting' | 'settling' | 'running' | 'broken' = 'starting'
  const broken = (error: string) => {
    if (phase === 'running' || phase === 'broken') return
    phase = 'broken'
    clearTimeout(timer)
    onBroken(error)
  }
  let timer = setTimeout(() => broken('it didn’t finish starting'), START_MS)

  const resize = (height: unknown) => {
    if (typeof height !== 'number' || !Number.isFinite(height)) return
    onHeight(Math.min(Math.max(Math.ceil(height), 1), MAX_HEIGHT))
  }

  return {
    hear(data: unknown) {
      const message = (data ?? {}) as { type?: unknown; empty?: unknown; ignored?: unknown; height?: unknown; error?: unknown }
      if (message.type === 'error' && phase === 'running') onError(String(message.error).slice(0, MAX_ERROR_CHARS))
      else if (message.type === 'error') broken(String(message.error))
      else if (message.type === 'size') resize(message.height)
      else if (message.type === 'started' && phase === 'starting') {
        if (message.empty) return broken('it shows nothing')
        if (message.ignored) return broken('it doesn’t show the answer')
        phase = 'settling'
        clearTimeout(timer)
        timer = setTimeout(() => (phase = 'running'), SETTLE_MS)
        resize(message.height)
        onStarted()
      }
    },
    stop() {
      phase = 'broken'
      clearTimeout(timer)
    },
  }
}
