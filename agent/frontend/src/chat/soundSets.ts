import type { SoundKind } from './sounds'
import stepsApproval from './sound-sets/steps-approval.mp3?url&no-inline'
import stepsDone from './sound-sets/steps-done.mp3?url&no-inline'
import shiftApproval from './sound-sets/shift-approval.mp3?url&no-inline'
import shiftDone from './sound-sets/shift-done.mp3?url&no-inline'
import pulseApproval from './sound-sets/pulse-approval.mp3?url&no-inline'
import pulseDone from './sound-sets/pulse-done.mp3?url&no-inline'
import computeApproval from './sound-sets/compute-approval.mp3?url&no-inline'
import computeDone from './sound-sets/compute-done.mp3?url&no-inline'
import glideApproval from './sound-sets/glide-approval.mp3?url&no-inline'
import glideDone from './sound-sets/glide-done.mp3?url&no-inline'
import signalApproval from './sound-sets/signal-approval.mp3?url&no-inline'
import signalDone from './sound-sets/signal-done.mp3?url&no-inline'
import focusApproval from './sound-sets/focus-approval.mp3?url&no-inline'
import focusDone from './sound-sets/focus-done.mp3?url&no-inline'
import resolveApproval from './sound-sets/resolve-approval.mp3?url&no-inline'
import resolveDone from './sound-sets/resolve-done.mp3?url&no-inline'
import servoApproval from './sound-sets/servo-approval.mp3?url&no-inline'
import servoDone from './sound-sets/servo-done.mp3?url&no-inline'
import humApproval from './sound-sets/hum-approval.mp3?url&no-inline'
import humDone from './sound-sets/hum-done.mp3?url&no-inline'

/** A pair of sounds to choose in the settings. Where they're from: `sound-sets/CREDITS.md`. */
export type SoundSet = {
  /** As the backend keeps it (see its `sounds.rs`, which lists them too). */
  id: string
  name: string
  /** The sounds' files. */
  files: Record<SoundKind, string>
}

/** The set of the user's own files. */
export const CUSTOM = 'custom'

/** The sets, in the settings' order; the user's own comes after them. The first is the default, and
 * plays whenever the chosen sound can't. */
export const SOUND_SETS: readonly SoundSet[] = [
  { id: 'steps', name: 'Steps', files: { done: stepsDone, approval: stepsApproval } },
  { id: 'shift', name: 'Shift', files: { done: shiftDone, approval: shiftApproval } },
  { id: 'pulse', name: 'Pulse', files: { done: pulseDone, approval: pulseApproval } },
  { id: 'compute', name: 'Compute', files: { done: computeDone, approval: computeApproval } },
  { id: 'glide', name: 'Glide', files: { done: glideDone, approval: glideApproval } },
  { id: 'signal', name: 'Signal', files: { done: signalDone, approval: signalApproval } },
  { id: 'focus', name: 'Focus', files: { done: focusDone, approval: focusApproval } },
  { id: 'resolve', name: 'Resolve', files: { done: resolveDone, approval: resolveApproval } },
  { id: 'servo', name: 'Servo', files: { done: servoDone, approval: servoApproval } },
  { id: 'hum', name: 'Hum', files: { done: humDone, approval: humApproval } },
]
