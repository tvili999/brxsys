import { Check, Clock, LoaderCircle, MessageCircleQuestionMark, Square, X } from '@brxsys/ui-kit/icons'

/** How each state of a step looks. */
export const STEP_LOOKS = {
  queued: { tone: 'neutral', label: 'Queued', Icon: Clock },
  running: { tone: 'blue', label: 'Running', Icon: LoaderCircle },
  waiting: { tone: 'peach', label: 'Waiting', Icon: MessageCircleQuestionMark },
  succeeded: { tone: 'green', label: 'Done', Icon: Check },
  failed: { tone: 'rose', label: 'Failed', Icon: X },
  stopped: { tone: 'neutral', label: 'Stopped', Icon: Square },
} as const
