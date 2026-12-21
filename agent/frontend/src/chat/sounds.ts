/**
 * The short sounds the chat plays when a run it follows finishes or waits for an approval, made
 * with Web Audio (no audio files). Which ones play is this browser's setting (`agent.sounds` in
 * localStorage), read when a sound is due, so a change in another tab applies at once.
 *
 * Browsers keep an `AudioContext` suspended until the page had a user gesture: the first
 * `pointerdown` or `keydown` creates or resumes it (see `unlockSoundsOnGesture`). A sound due while
 * it can't play is skipped quietly.
 *
 * The same session open in several tabs plays each event once: the tab that claims the event's key
 * first plays it (see `claim`).
 */

export type SoundKind = 'done' | 'approval'

export type SoundSettings = Record<SoundKind, boolean>

const SETTINGS_KEY = 'agent.sounds'
const DEFAULT_SETTINGS: SoundSettings = { done: true, approval: true }

/** The events claimed lately by any tab, and when the last sound started. */
const CLAIMS_KEY = 'agent.sounds.claimed'
/** How long a claimed event stays claimed, in ms. */
const CLAIM_MS = 10_000
/** Sounds start at least this far apart, in ms: a later one waits its turn. */
const GAP_MS = 600
/** A sound that would have to wait longer than this is skipped, in ms. */
const MAX_WAIT_MS = 2_500
/** How long resuming a suspended context may take before the sound is skipped, in ms. */
const RESUME_MS = 300

/** A note: when it starts and how long it lasts (s), its fundamental (Hz). */
type Note = [start: number, frequency: number, length: number]

/** Each sound: its notes, the relative gains of each note's partials (fundamental, 2nd, 3rd
 * harmonic), and the peak gain of the fundamental. */
const RECIPES: Record<SoundKind, { notes: Note[]; partials: number[]; peak: number }> = {
  // A soft rising chime, G5 then C6; about -9 dBFS at most.
  done: {
    notes: [
      [0, 784, 0.45],
      [0.14, 1046.5, 0.7],
    ],
    partials: [1, 0.25, 0.08],
    peak: 0.29,
  },
  // Ping-ping-ping, ending higher like a question; about -6 dBFS at most.
  approval: {
    notes: [
      [0, 880, 0.22],
      [0.16, 880, 0.22],
      [0.32, 1174.7, 0.45],
    ],
    partials: [1, 0.4, 0.15],
    peak: 0.4,
  },
}

/** This browser's sound settings: each on unless turned off. */
export function soundSettings(): SoundSettings {
  // Once storage refused a change, this page's own choice wins over what's stored.
  if (fallbackSettings) return { ...fallbackSettings }
  try {
    const stored = JSON.parse(localStorage.getItem(SETTINGS_KEY) ?? 'null') as Partial<SoundSettings> | null
    return {
      done: stored?.done !== false,
      approval: stored?.approval !== false,
    }
  } catch {
    return { ...DEFAULT_SETTINGS }
  }
}

/** Turns a sound on or off in this browser. */
export function setSoundSetting(kind: SoundKind, on: boolean) {
  const settings = { ...soundSettings(), [kind]: on }
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings))
    fallbackSettings = null
  } catch {
    // Storage may be off (private mode, blocked): the switch then lasts until the page closes.
    fallbackSettings = settings
  }
  for (const listener of listeners) listener()
}

/** The settings when localStorage can't keep them. */
let fallbackSettings: SoundSettings | null = null
const listeners = new Set<() => void>()

/** Calls `listener` when the settings change, here or in another tab; returns how to stop. */
export function subscribeSoundSettings(listener: () => void): () => void {
  listeners.add(listener)
  const onStorage = (event: StorageEvent) => {
    if (event.key === SETTINGS_KEY || event.key === null) listener()
  }
  window.addEventListener('storage', onStorage)
  return () => {
    listeners.delete(listener)
    window.removeEventListener('storage', onStorage)
  }
}

/** The settings as a string, for `useSyncExternalStore` (a stable value while they're the same). */
export function soundSettingsSnapshot(): string {
  const settings = soundSettings()
  return `${settings.done ? 1 : 0}${settings.approval ? 1 : 0}`
}

let context: AudioContext | null = null
/** The sounds' waveforms, made once per context. */
const waves = new Map<SoundKind, PeriodicWave>()
/** When this tab's last sound starts, as `Date.now()`. */
let lastStart = 0

type AudioContextClass = typeof AudioContext
const AudioContextOf = (): AudioContextClass | undefined =>
  typeof window === 'undefined'
    ? undefined
    : (window.AudioContext ??
      (window as unknown as { webkitAudioContext?: AudioContextClass }).webkitAudioContext)

/** The page's audio context, created if `create`; null without Web Audio. */
function audio(create: boolean): AudioContext | null {
  if (context || !create) return context
  const Context = AudioContextOf()
  if (!Context) return null
  try {
    context = new Context()
  } catch {
    return null
  }
  return context
}

/** Resumes the context if it's suspended; whether it runs. Never throws. Without a gesture yet it
 * doesn't try: resuming then only makes the browser warn in the console. */
async function running(ctx: AudioContext): Promise<boolean> {
  if (ctx.state === 'running') return true
  if (!hadGesture()) return false
  try {
    await Promise.race([ctx.resume(), new Promise((resolve) => setTimeout(resolve, RESUME_MS))])
  } catch {
    // Not allowed yet.
  }
  return (ctx.state as AudioContextState) === 'running'
}

/** Creates or resumes the audio context on the page's user gestures until it runs, so that sounds
 * due later can play. Returns how to stop listening. */
export function unlockSoundsOnGesture(): () => void {
  if (!AudioContextOf()) return () => {}
  const unlock = () => {
    // Not every event is a gesture that lets audio start (Shift, Esc, a touch's pointerdown):
    // creating or resuming the context on one only warns, so wait for one that is.
    if (!isGesture()) return
    const ctx = audio(true)
    if (!ctx) return stop()
    if (ctx.state === 'running') return stop()
    ctx.resume().then(
      () => ctx.state === 'running' && stop(),
      () => {},
    )
  }
  const stop = () => {
    for (const type of GESTURE_EVENTS) window.removeEventListener(type, unlock, true)
  }
  for (const type of GESTURE_EVENTS) window.addEventListener(type, unlock, true)
  return stop
}

/** The events that may be a user gesture: a touch's comes with `pointerup`, not `pointerdown`. */
const GESTURE_EVENTS = ['pointerdown', 'pointerup', 'keydown'] as const

type UserActivation = { hasBeenActive: boolean; isActive: boolean }
const userActivation = () => (navigator as Navigator & { userActivation?: UserActivation }).userActivation

/** Whether the page had a user gesture (unknown: assume so), without which creating or resuming a
 * context only warns. */
const hadGesture = () => userActivation()?.hasBeenActive ?? true

/** Whether the event being handled is a user gesture (unknown: assume so). */
const isGesture = () => userActivation()?.isActive ?? true

/**
 * Plays a sound for an event of a run followed here, if it's on in this browser's settings and no
 * other tab played the same event (`key`, the same in every tab). Quietly does nothing when audio
 * can't play.
 */
export async function playSound(kind: SoundKind, key: string): Promise<void> {
  if (!soundSettings()[kind]) return
  const ctx = audio(hadGesture())
  if (!ctx || !(await running(ctx))) return
  const delay = await claim(`${kind}:${key}`)
  if (delay === null) return
  schedule(ctx, kind, delay)
}

/** Plays a sound now, whatever the settings say: the preview in the settings. Called on a click, it
 * also unlocks audio. */
export function previewSound(kind: SoundKind) {
  const ctx = audio(true)
  if (!ctx) return
  void running(ctx).then((ok) => {
    if (!ok) return
    // Repeated clicks queue a few previews at most, not a long run of sounds.
    const delay = Math.max(0, lastStart + GAP_MS - Date.now())
    if (delay <= MAX_WAIT_MS) schedule(ctx, kind, delay)
  })
}

/** Plays the sound `delay` ms from now. */
function schedule(ctx: AudioContext, kind: SoundKind, delay: number) {
  lastStart = Math.max(lastStart, Date.now() + delay)
  const recipe = RECIPES[kind]
  let wave = waves.get(kind)
  if (!wave) {
    // A sum of sine partials: the fundamental and its harmonics, at their own gains.
    const imag = new Float32Array([0, ...recipe.partials])
    wave = ctx.createPeriodicWave(new Float32Array(imag.length), imag, { disableNormalization: true })
    waves.set(kind, wave)
  }
  const start = ctx.currentTime + delay / 1000 + 0.01
  for (const [at, frequency, length] of recipe.notes) {
    const t = start + at
    const osc = ctx.createOscillator()
    osc.setPeriodicWave(wave)
    osc.frequency.value = frequency
    const gain = ctx.createGain()
    // A 5 ms attack, then an exponential decay, exp(-6 t / length): about -52 dB at its end.
    gain.gain.setValueAtTime(0, t)
    gain.gain.linearRampToValueAtTime(recipe.peak, t + 0.005)
    gain.gain.exponentialRampToValueAtTime(recipe.peak * Math.exp(-6), t + length)
    osc.connect(gain).connect(ctx.destination)
    osc.start(t)
    osc.stop(t + length + 0.02)
    osc.onended = () => gain.disconnect()
  }
}

/** The claimed events (key → when), and when the last sound of any tab starts. */
type Claims = { keys: Record<string, number>; last: number }

/**
 * Claims an event for this tab: null when a tab claimed it already (or the sounds before it would
 * make it wait too long); else how long to wait before playing it, so that sounds don't start on
 * top of each other. Atomic across tabs under a Web Lock where there is one; else a plain
 * read-then-write of localStorage, which two tabs can race only by a few ms.
 */
async function claim(key: string): Promise<number | null> {
  const locks = (navigator as Navigator & { locks?: LockManager }).locks
  if (locks) {
    try {
      return await locks.request('agent-sounds', () => claimNow(key))
    } catch {
      // Locks refused (e.g. an opaque origin): without them.
    }
  }
  return claimNow(key)
}

/** This tab's claims, when localStorage can't keep them. */
let localClaims: Claims = { keys: {}, last: 0 }

/**
 * The claims as stored, keeping only what makes sense: times that are finite numbers and not in the
 * future beyond what a claim can set, so that a broken or tampered value can neither break the
 * sounds nor silence them until some far-off time.
 */
function validClaims(raw: unknown, now: number): Claims {
  const time = (value: unknown, max: number) =>
    typeof value === 'number' && Number.isFinite(value) && value <= max ? value : null
  const claims: Claims = { keys: {}, last: 0 }
  if (!raw || typeof raw !== 'object') return claims
  const { keys, last } = raw as { keys?: unknown; last?: unknown }
  if (keys && typeof keys === 'object' && !Array.isArray(keys)) {
    for (const [known, at] of Object.entries(keys)) {
      const valid = time(at, now)
      if (valid !== null) claims.keys[known] = valid
    }
  }
  claims.last = time(last, now + MAX_WAIT_MS) ?? 0
  return claims
}

function claimNow(key: string): number | null {
  const now = Date.now()
  let claims = localClaims
  let stored = true
  try {
    claims = validClaims(JSON.parse(localStorage.getItem(CLAIMS_KEY) ?? 'null'), now)
  } catch {
    stored = false
  }
  if (now - (claims.keys[key] ?? -Infinity) < CLAIM_MS) return null
  const delay = Math.max(0, Math.max(claims.last, lastStart) + GAP_MS - now)
  if (!Number.isFinite(delay) || delay > MAX_WAIT_MS) return null
  const keys: Record<string, number> = {}
  for (const [known, at] of Object.entries(claims.keys)) if (now - at < CLAIM_MS) keys[known] = at
  keys[key] = now
  const next: Claims = { keys, last: now + delay }
  localClaims = next
  if (stored) {
    try {
      localStorage.setItem(CLAIMS_KEY, JSON.stringify(next))
    } catch {
      // Full or blocked: this tab's claims only.
    }
  }
  return delay
}
