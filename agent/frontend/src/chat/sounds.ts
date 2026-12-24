import { api, type Sounds } from '../api'
import { attention } from './presence'
import { CUSTOM, SOUND_SETS } from './soundSets'

/**
 * The short sounds the chat plays when a run it follows finishes or waits for an approval, with Web
 * Audio. When each one plays is this browser's setting (`agent.sounds` in localStorage), read when a
 * sound is due, so a change in another tab applies at once. What they sound like is the user's
 * choice, on all their devices: a set of `soundSets.ts` or their own files (see the backend's
 * `sounds.rs`), asked for when a sound is due too. The default set plays when the chosen sound can't.
 *
 * Browsers keep an `AudioContext` suspended until the page had a user gesture: the first
 * `pointerdown` or `keydown` creates or resumes it (see `unlockSoundsOnGesture`). A sound due while
 * it can't play is skipped quietly.
 *
 * The same session open in several tabs plays each event once: the tab that claims the event's key
 * first plays it (see `claim`).
 */

export type SoundKind = 'done' | 'approval'

/** When a sound plays: `session` while its session isn't being looked at (another one is, or none),
 * `app` while no page of the agent is (see `presence.ts`). */
export type PlayWhen = 'always' | 'session' | 'app' | 'never'

export type SoundSettings = Record<SoundKind, PlayWhen>

const SETTINGS_KEY = 'agent.sounds'
const DEFAULT_SETTINGS: SoundSettings = { done: 'session', approval: 'always' }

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

/** How long asking for the user's choice, or loading its sound, may hold up a sound, in ms. */
const LOAD_MS = 1_500

/** A setting as stored. It was whether the sound is on before it was when it plays: off stays so. */
function playWhen(stored: unknown, kind: SoundKind): PlayWhen {
  switch (stored) {
    case 'always':
    case 'session':
    case 'app':
    case 'never':
      return stored
    case false:
      return 'never'
    default:
      return DEFAULT_SETTINGS[kind]
  }
}

/** This browser's sound settings. */
export function soundSettings(): SoundSettings {
  // Once storage refused a change, this page's own choice wins over what's stored.
  if (fallbackSettings) return { ...fallbackSettings }
  try {
    const stored = JSON.parse(localStorage.getItem(SETTINGS_KEY) ?? 'null') as Partial<
      Record<SoundKind, unknown>
    > | null
    return { done: playWhen(stored?.done, 'done'), approval: playWhen(stored?.approval, 'approval') }
  } catch {
    return { ...DEFAULT_SETTINGS }
  }
}

/** Sets when a sound plays in this browser. */
export function setSoundSetting(kind: SoundKind, when: PlayWhen) {
  const settings = { ...soundSettings(), [kind]: when }
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings))
    fallbackSettings = null
  } catch {
    // Storage may be off (private mode, blocked): the choice then lasts until the page closes.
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
  const { done, approval } = soundSettings()
  return `${done} ${approval}`
}

let context: AudioContext | null = null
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

/** Whether a sound for a session is wanted now, by this browser's settings and what the user is
 * looking at. */
async function wanted(kind: SoundKind, session: number): Promise<boolean> {
  const when = soundSettings()[kind]
  if (when === 'always' || when === 'never') return when === 'always'
  const has = await attention(session)
  return when === 'session' ? has !== 'session' : has === null
}

/**
 * Plays a sound for an event of a session's run followed here, if this browser's settings want it
 * now and no other tab played the same event (`key`, the same in every tab). Quietly does nothing
 * when audio can't play.
 */
export async function playSound(kind: SoundKind, session: number, key: string): Promise<void> {
  if (!(await wanted(kind, session))) return
  const ctx = audio(hadGesture())
  if (!ctx || !(await running(ctx))) return
  // Loaded before it's claimed, so that the claim's delay still holds when it plays. A chosen sound
  // that takes too long is replaced by the default set's, like one that can't be loaded.
  const buffer = (await inTime(loadChosen(ctx, kind), null)) ?? (await inTime(loadSound(ctx, kind, null), null))
  if (!buffer) return
  const delay = await claim(`${kind}:${key}`)
  if (delay === null) return
  schedule(ctx, buffer, delay)
}

/** Stops the preview playing, or keeps the one loading from playing. */
let stopPreview = () => {}

/** Plays a choice's sound now, whatever the settings say: the preview in the settings. It takes the
 * place of the preview before. Called on a click, it also unlocks audio. */
export function previewSound(kind: SoundKind, sounds: Sounds | null) {
  const ctx = audio(true)
  if (!ctx) return
  stopPreview()
  let stopped = false
  stopPreview = () => {
    stopped = true
  }
  void Promise.all([running(ctx), loadSound(ctx, kind, sounds)]).then(([ok, buffer]) => {
    if (ok && buffer && !stopped) stopPreview = schedule(ctx, buffer, 0)
  })
}

/** What a promise gives, or `fallback` when it takes longer than `LOAD_MS`. */
const inTime = <T>(promise: Promise<T>, fallback: T): Promise<T> =>
  Promise.race([promise, new Promise<T>((resolve) => setTimeout(resolve, LOAD_MS, fallback))])

/** The user's choice as last heard, for when it can't be asked for. */
let lastChoice: Sounds | null = null

/** The sound the user chose for an event, as `loadSound` gives it. */
async function loadChosen(ctx: AudioContext, kind: SoundKind): Promise<AudioBuffer | null> {
  try {
    lastChoice = await api.sounds(AbortSignal.timeout(LOAD_MS / 2))
  } catch {
    // Offline, or not signed in: the choice as it was.
  }
  return loadSound(ctx, kind, lastChoice)
}

/** The sounds loaded, by file (or custom sound's id). */
const buffers = new Map<string, Promise<AudioBuffer>>()

/** A choice's sound for an event, or the default set's when there's none or it can't be loaded or
 * decoded; null when that can't either. Never throws. */
async function loadSound(ctx: AudioContext, kind: SoundKind, sounds: Sounds | null): Promise<AudioBuffer | null> {
  const fallback = SOUND_SETS[0].files[kind]
  const custom = sounds?.set === CUSTOM ? sounds.custom[kind] : null
  if (custom) {
    const buffer = await loadBuffer(ctx, `custom:${custom.id}`, () => api.customSound(kind))
    if (buffer) return buffer
  }
  const file = SOUND_SETS.find((set) => set.id === sounds?.set)?.files[kind] ?? fallback
  const buffer = await loadBuffer(ctx, file, () => fetchFile(file))
  return buffer || file === fallback ? buffer : loadBuffer(ctx, fallback, () => fetchFile(fallback))
}

/** A sound loaded and decoded once, kept by its key; null when it can't be. */
async function loadBuffer(
  ctx: AudioContext,
  key: string,
  load: () => Promise<ArrayBuffer>,
): Promise<AudioBuffer | null> {
  let buffer = buffers.get(key)
  if (!buffer) {
    buffer = load().then((data) => ctx.decodeAudioData(data))
    buffers.set(key, buffer)
  }
  try {
    return await buffer
  } catch {
    // Tried again next time.
    buffers.delete(key)
    return null
  }
}

async function fetchFile(url: string): Promise<ArrayBuffer> {
  const response = await fetch(url)
  if (!response.ok) throw new Error(`couldn't load ${url} (${response.status})`)
  return response.arrayBuffer()
}

/** The longest custom sound, in seconds. */
const MAX_SECONDS = 10
/** The largest custom sound, as the backend takes them. */
const MAX_BYTES = 2 * 1024 * 1024

/** Checks that a file can be a custom sound: this browser can play it, and it isn't too long or
 * big. Throws an error that says what's wrong. */
export async function checkSoundFile(file: File): Promise<void> {
  if (file.size > MAX_BYTES) throw new Error(`It's over ${MAX_BYTES / 1024 / 1024} MB.`)
  const Offline = typeof window === 'undefined' ? undefined : window.OfflineAudioContext
  if (!Offline) throw new Error("This browser can't play sounds.")
  let buffer: AudioBuffer
  try {
    // Decoding needs a context, but not one that may play.
    buffer = await new Offline(1, 1, 44_100).decodeAudioData(await file.arrayBuffer())
  } catch {
    throw new Error("This browser can't play it. Try an MP3 or WAV file.")
  }
  if (buffer.duration > MAX_SECONDS) throw new Error(`It's longer than ${MAX_SECONDS} seconds.`)
}

/** Plays a loaded sound `delay` ms from now. Returns how to stop it. */
function schedule(ctx: AudioContext, buffer: AudioBuffer, delay: number): () => void {
  lastStart = Math.max(lastStart, Date.now() + delay)
  const source = ctx.createBufferSource()
  source.buffer = buffer
  source.connect(ctx.destination)
  source.start(ctx.currentTime + delay / 1000 + 0.01)
  return () => source.stop()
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
