import { session } from './session'

export type Folder = {
  id: number
  parent_id: number | null
  name: string
  created_at: string
}

export type Effort = 'low' | 'medium' | 'high' | 'xhigh' | 'max'

/** A model provider that answered with models; `id` is its package. */
export type Provider = {
  id: string
  name: string
  /** A dev tunnel rather than an installed package. */
  dev: boolean
  models: Model[]
  /** The ids of its models that are auto models; only the routes provider has them. */
  auto_models?: string[]
}

export type Model = {
  id: string
  name: string
  /** Lowest first; empty when the model has none. */
  efforts: Effort[]
  default_effort: Effort | null
  /** How many tokens its context holds; left out when the provider doesn't say. */
  context_window?: number
  /** One short sentence on what the model is good for; left out when the provider doesn't say. */
  hint?: string
}

/** A model route: an ordered list of provider models (see the backend's `routes.rs`). */
export type RouteEntry = { provider: string; model: string }
export type RouteDraft = { name: string; entries: RouteEntry[] }
export type RouteLimit = { provider: string; reason: string; resets_at: number; reset_known: boolean }
export type RouteView = RouteDraft & {
  id: number
  /** The index of the entry runs go to. */
  active: number
  limits: RouteLimit[]
  /** Why runs are stopped, while the active entry is at its usage limit. */
  stopped: string | null
}

/** What an auto model's requests are for, which picks its route (see the backend's `router.rs`),
 * in the order they're shown: a turn plans until a file is edited in it, then implements. */
export const TIERS = ['plan', 'implement'] as const
export type Tier = (typeof TIERS)[number]
/** An auto model: a model of the routes provider with a route for each tier, by route id. */
export type AutoModelDraft = { name: string; tiers: Record<Tier, number> }
export type AutoModel = AutoModelDraft & { id: number }

/** What a session talks to. */
export type ModelChoice = { provider: string; model: string; effort: Effort | null }

/** How full a session's context is, in tokens, as its last measured reply left it: the whole prompt
 * (system prompt and tools included) and that reply. `used` is null until a reply reports it, and
 * again after a compaction; `window` is that model's, null when its provider doesn't say. */
export type ContextSize = { used: number | null; window: number | null }

/** How readily a session's agent asks for approval before a tool call. */
export type Approvals = 'normal' | 'relaxed'

export type Session = {
  id: number
  folder_id: number | null
  title: string
  /** Unset until chosen. */
  provider: string | null
  model: string | null
  effort: Effort | null
  /** Taken by the next message's run. */
  approvals: Approvals
  /** Whether its long side jobs may run in a branch of it. Taken by the next message's run; always off
   * for a subagent. */
  work_in_branches: boolean
  created_at: string
  /** When the last message came. */
  updated_at: string
  /** Whether a reply is on the way. */
  running: boolean
  /** Whether it waits for the user: its run for them to approve a tool call, or, while none goes on,
   * its last reply for them to answer a UI in it. */
  waiting: boolean
  context: ContextSize
  /** For a subagent: the session that started it, and the id of the `agents_start` call that did. */
  parent_id: number | null
  parent_call: string | null
  /** How its last run ended (`end_turn`, `stopped`, `error`, `round_limit`; `running` while one
   * goes on), and with what error; null before its first run. */
  last_end: string | null
  last_error: string | null
  /** When that run started (while it goes on) or ended. */
  last_end_at: string | null
  /** When it was saved; null while it's temporary: deleted after a while without activity. */
  saved_at: string | null
  /** When a temporary session will be deleted if nothing happens in it; null for a saved one and a
   * subagent, which goes with its parent. */
  expires_at: string | null
  /** For an auto model: the tier its requests go to (null until the first), and the one chosen
   * for the next request, until it's made. */
  phase: Tier | null
  next_phase: Tier | null
}

/** Where a subagent is: `starting` until its session exists, then as its parent's run tells it.
 * Another string is a status this page doesn't know (yet). */
export type SubagentStatus =
  | 'starting'
  | 'running'
  | 'waiting_for_approval'
  | 'done'
  | 'failed'
  | 'stopped'
  | 'deleted'
  | (string & {})

/** A subagent's state, as its parent's run tells it in `subagent` events. */
export type SubagentState = {
  /** Its session. */
  id: number
  status: SubagentStatus
  /** How many tool calls its run made. */
  tool_calls: number
  /** Its latest tool call, in one line. */
  activity: string | null
  /** When this page heard of this status (its clock): an end's time until the list has it. */
  heard_at?: number
}

export type TextBlock = {
  type: 'text'
  text: string
  /** Set on the note, in a user message, that the session's approvals changed to this. */
  approvals?: Approvals
  /** Set on the summary a compaction stored, as the user's message: the model sees the
   * conversation from it on. */
  compaction?: boolean
  /** Set on a summary the run wrote by itself, as the context was nearly full: how full, in percent. */
  auto?: number
  /** Set on a message's text that a compaction by itself kept word for word after its summary,
   * in the summary's message, with which one it is: the session's first message, one the run was
   * working on, or one newer than the summary. The page shows it where it was said. */
  kept?: 'first' | 'request' | 'new'
  /** Set on what starts a side job's first message, with the id of the session whose conversation it
   * knows. The text is for the model. */
  side_job?: number
  /** Set on a message a package (e.g. the kanban's watchdog) sent in the user's name, with the
   * package's name; empty when the call didn't name one. The model sees it as the user's. */
  watchdog?: string
  /** Set on a note a package (e.g. a script's reminder) added for the user without asking for a
   * reply, with the package's name; empty when the call didn't name one. No run answered it. */
  note?: string
  /** Set on the user's answer of a UI, with which one: its id and `<package>/<name>`. The text is for
   * the model. */
  ui_answer?: { id: number; ui: string }
}
export type ThinkingBlock = { type: 'thinking'; thinking: string }
/** An image a tool gave, in its result: kept in the system's file store (`/api/files/<id>`). */
export type ImageBlock = { type: 'image'; file_id: string; media_type: string; width: number; height: number }
/** A file the user attached to a message, after its text: in the system's file store
 * (`/api/files/<id>`). */
export type FileBlock = { type: 'file'; file_id: string; filename: string; content_type: string; size: number }
/** A call of one of the tools packages give the agent, in a reply. */
export type ToolUseBlock = { type: 'tool_use'; id: string; name: string; input: Record<string, unknown> }
/** What a call gave, in the user message after the reply. */
export type ToolResultBlock = {
  type: 'tool_result'
  tool_use_id: string
  content: (TextBlock | ImageBlock)[]
  is_error?: boolean
}

export type ContentBlock =
  | TextBlock
  | ThinkingBlock
  | ToolUseBlock
  | ToolResultBlock
  | FileBlock
  | { type: 'unknown'; [key: string]: unknown }

/** The tokens a reply took, as its provider reported them. */
export type Usage = { input: number; output: number; cache_read: number; cache_write: number }

/** What answered a reply: the provider and its model, and the route and the auto model's tier when
 * it went through them. */
export type ServedBy = { provider: string; model: string; route?: string; tier?: Tier }

export type Message = {
  id: number
  role: 'user' | 'assistant'
  content: ContentBlock[]
  /** On replies whose provider said what they took. */
  usage?: Usage
  /** On replies stored since the agent kept it. */
  served_by?: ServedBy
  created_at: string
}

/** A page of a session's messages, oldest first. */
export type MessagePage = {
  messages: Message[]
  /** Whether the range asked for has older messages than the page. */
  has_more: boolean
}

/** Which page of a session's messages: the `limit` newest below `before` and above `after`. */
export type PageRange = { before?: number; after?: number; limit?: number }

/** How many messages a page has, unless the call says (the API's default). */
export const PAGE_SIZE = 50

/** What a run sends while it answers (see `runs.rs`). */
export type RunEvent =
  /** The run compacts the session rather than answering: it ends with the stored summary. A run
   * that answers sends it too when it compacts by itself, and `compacted` once that's over. */
  | { type: 'compacting' }
  /** A run's compaction by itself is over, with why it failed if it did; it answers again. */
  | { type: 'compacted'; error: string | null }
  | { type: 'message'; message: Message }
  | { type: 'text'; text: string }
  | { type: 'thinking'; thinking: string }
  | { type: 'tool_use'; id: string; name: string; input: Record<string, unknown> }
  /** A tool call waits for the user's approval; the reason may be empty. */
  | { type: 'approval'; id: string; reason: string }
  /** It no longer waits. */
  | { type: 'answered'; id: string }
  /** A call starts running; the ones after it wait their turn. */
  | { type: 'tool_start'; id: string }
  /** A call's result as soon as it has one; stored with the others when the reply's calls are done. */
  | { type: 'tool_result'; id: string; content: (TextBlock | ImageBlock)[]; is_error: boolean }
  /** How full the context is now: after a reply that said what it took, or a compaction. */
  | ({ type: 'usage' } & ContextSize)
  /** One of the session's subagents changed: it started, called a tool, waits for an
   * approval or got one, or ended. A page attaching mid-run gets each one's latest. */
  | ({ type: 'subagent' } & SubagentState)
  /** The run folded the work before its message, as the session's fold of this number. */
  | { type: 'folded'; number: number }
  | { type: 'error'; message: string }
  /** The session's next queued message started a run of its own, right before `done`: a page
   * follows that one next. */
  | { type: 'next' }
  | { type: 'done' }

/** A message (or a compaction) the user sent while the session's run went on: it waits for the
 * run to end, and is sent in its turn (see `queue.rs`). */
export type Queued = {
  id: number
  /** A compaction's text is what its summary should focus on, and may be empty. */
  kind: 'message' | 'compact'
  text: string
  /** The files attached to a message. */
  files: FileBlock[]
  /** The UI it's the user's answer of; it can't be removed then. */
  ui_id: number | null
  created_at: string
}

/** A UI of a package the agent made for its reply (see `uis.rs`): a link to `brx-ui:<id>` in a reply
 * shows it. */
export type PackageUi = {
  id: number
  /** The `ui_create` call that made it. */
  call_id: string
  package: string
  name: string
  params: unknown
  /** Its page in the package. */
  path: string
  /** The ways it can be shown, at least one. */
  display: ('inline' | 'block')[]
  /** What its package knows it by, if it gave something back when it was told of the UI. */
  reference: string | null
  /** Whether the user answers it. */
  answers: boolean
  /** What they answered, and when; null until they do. */
  answer: unknown
  answered_at: string | null
}

/** A folded part of a session (see `folds.rs`): of its messages from the first to the last, the model
 * gets only the user's messages, the answers and the note. */
export type Fold = {
  number: number
  first_message: number
  last_message: number
  note: string
  /** About how many tokens it took, and takes now. */
  tokens_before: number
  tokens_after: number
  /** Not once the session was compacted after it. */
  can_unfold: boolean
}

/** The agent's own settings, the same for every user. Each limit is a whole number of at least 1. */
export type Settings = {
  /** How many subagents one session may have running at once. */
  max_subagents_per_session: number
  /** How many subagents may run at once across all sessions. */
  max_subagents: number
  /** How many days a session that isn't saved is kept without activity: 1 to 90. */
  temporary_session_days: number
  /** The model new sessions start with, for everyone; null for none (they start with the model used
   * last). Kept while no provider offers it, and skipped meanwhile. Its effort is null for the
   * model's default. */
  default_model: ModelChoice | null
  /** The model of the voice panel, for everyone; null for the small model of the session's provider,
   * at its lowest effort. */
  voice_model: ModelChoice | null
  /** What turns speech into text in the voice panel, for everyone; null for the browser's own. */
  speech_to_text: RecognizerChoice | null
  /** Whether new sessions work in branches, for everyone. */
  work_in_branches: boolean
}

/** A model of a speech-to-text provider, by its package's name. */
export type RecognizerChoice = { provider: string; model: string }

/** What a speech-to-text provider says of a model: `languages` are ISO 639-1 codes. */
export type RecognizerModel = { id: string; name: string; languages: string[]; interim: boolean; one_voice?: boolean }

/** A speech-to-text provider with the models that are ready. */
export type RecognizerProvider = { id: string; name: string; dev: boolean; models: RecognizerModel[] }

/** The recognizer chosen in the settings as it is now: `ready` is null when it can't listen, and
 * `problem` says why. */
export type ChosenRecognizer = RecognizerChoice & { ready: RecognizerModel | null; problem: string | null }

/** What a call of the voice model is for: answering the user, or rewriting the draft. */
export type VoicePurpose = 'reply' | 'draft'

/** A text-to-speech provider with the voices that are ready; their languages are ISO 639-1 codes. */
export type VoiceProvider = {
  id: string
  name: string
  dev: boolean
  voices: { id: string; name: string; languages: string[] }[]
}

/** A voice of a text-to-speech provider, by its package's name. */
export type VoiceChoice = { provider: string; voice: string }

/** What cut off an answer that was read aloud (see `Cut` in `voice.rs`). `headphones` is only in events
 * from before it could listen on loudspeakers. */
export type VoiceCut = 'speech' | 'click' | 'sent' | 'off' | 'headphones' | 'left' | 'cancelled' | 'next' | 'failed'

/** What stopped the voice model's action. */
export type VoiceStop = 'user' | 'speech' | 'edit' | 'answer' | 'left' | 'restart'

/** Whom the user talks with in the voice panel: a separate model, or the session itself, in a branch of it. */
export type TalkWith = 'model' | 'session'

/** A topic on the voice model's agenda, for a done one with what was decided. */
export type VoiceTopic = { state: 'now' | 'next' | 'done'; text: string }

/** Something that happened in a session's voice conversation (see `voice.rs`), with its place in the
 * order and its time. */
export type VoiceEvent = { id: number; at: string } & (
  | { kind: 'heard'; key: string; text: string; language?: string; timing?: VoiceTiming }
  | { kind: 'turn_ended' }
  /** `through` is the last phrase it reads, by its event. */
  | {
      kind: 'call_started'
      purpose: VoicePurpose
      through: number
      provider: string | null
      model: string | null
      effort: Effort | null
      /** It answers in a branch of the session (see `VoicePreferences.talk_with`). */
      branch?: true
      /** It tells the news of the session up to this event. */
      news?: number
    }
  | { kind: 'first_text'; call: number; purpose: VoicePurpose }
  | {
      kind: 'call_finished'
      call: number
      purpose: VoicePurpose
      text: string
      /** The tool it called. */
      tool?: 'send_draft'
      /** For a reply: the topics in their order. Without one the last stays. */
      agenda?: VoiceTopic[]
      /** The phrases (by their events) that it took as said to somebody else: they count as not said. */
      not_for_me?: number[]
      /** In a branch of the session: the tools it called, `refused` for those that don't just read. */
      looked_up?: { name: string; refused: boolean }[]
      /** In a branch: what it passes on to the session; empty when it withdraws what it did last. */
      message?: string
      served_by: ServedBy
      usage: Usage | null
    }
  /** The user said that what the call took as not for it was: it counts as said now. */
  | { kind: 'for_me'; call: number; key: string; text: string; language?: string }
  | { kind: 'call_cancelled'; call: number; purpose: VoicePurpose; text: string }
  | { kind: 'call_failed'; call: number; purpose: VoicePurpose; text: string; error: string }
  /** The call asked to send the draft; `action` is this event in those that follow. It waits for the
   * draft, then counts down, and ends cancelled, failed or sent. */
  | { kind: 'action_started'; call: number; name: 'send_draft'; through: number }
  /** The same for a message for the session, in a branch: it counts down at once, and is held while the user
   * talks on. */
  | { kind: 'action_started'; call: number; name: 'send_message'; through: number; text: string }
  | { kind: 'action_counting'; action: number; ms: number }
  | { kind: 'action_held'; action: number }
  | { kind: 'message_sent'; action: number; text: string; through: number; queued: boolean }
  | { kind: 'action_cancelled'; action: number; by: VoiceStop }
  | { kind: 'action_failed'; action: number; error: string }
  /** What the session did, with its last message. `over`: it doesn't wait for an approval any more. */
  | { kind: 'session_news'; state: 'done' | 'asks' | 'failed' | 'approval' | 'over'; text?: string; error?: string }
  /** The draft, as the user or a send left it, and the last phrase that's in it. A send leaves the
   * topics of the `agenda` open. */
  | { kind: 'edited'; text: string; through: number }
  | { kind: 'sent'; text: string; through: number; action?: number; agenda?: VoiceTopic[] }
  /** The call's answer is read aloud (`voice` is null for the browser's), then how that ended: it's
   * `by` nothing when it was read to its end. Both came `waited` ms after they happened. */
  | { kind: 'speaking_started'; call: number; language: 'hu' | 'en'; voice: VoiceChoice | null; waited: number }
  /** It paused at a sound, for `ms`, with what was `heard` in it. Then it went on, unless it was cut off
   * `by` something: `speech` when the sound was the user talking. */
  | { kind: 'speaking_paused'; speaking: number; number: number; ms: number; heard: string; by?: VoiceCut; waited: number }
  | { kind: 'speaking_ended'; speaking: number; text: string; by?: VoiceCut; error?: string; waited: number }
)

/** How a phrase was heard, for the debug view. Its times are in ms back from when the phrase's final
 * text came, which was `waited` before the event's own time. */
export type VoiceTiming = {
  waited: number
  /** When the user started and stopped speaking, where the recognizer told. */
  speech_start: number | null
  speech_end: number | null
  /** How long recognizing it took, where the recognizer told. */
  took?: number
  /** What it was understood as on the way, and how many more of those there were. */
  interims: { before: number; text: string }[]
  left_out: number
}

/** What a call of the voice model was sent. */
export type VoiceRequest = {
  model: string
  effort?: Effort | null
  system?: string | null
  messages: { role: 'user' | 'assistant'; content: ContentBlock[] }[]
  tools?: { name: string; description: string }[]
  /** In a branch of the session: how many of the session's messages came before these. Its system prompt
   * and tools are the session's, and aren't here. */
  before?: number
}

/** What the stream of a voice conversation sends: its events, and between them the text the calls
 * write (`whole`: all of it so far). `ready` comes once everything stored did, with the time by the
 * clock the events have theirs from. */
export type VoiceStreamEvent =
  | ({ type: 'event' } & VoiceEvent)
  | { type: 'text'; call: number; text: string; whole: boolean }
  | { type: 'ready'; now: string; talk_with: TalkWith }

/** What the user chose in the voice panel, on all their devices. */
export type VoicePreferences = {
  language: 'hu' | 'en' | null
  audio_notice_seen: boolean
  /** Whether the answers are read aloud. */
  speak: boolean
  /** With what, by language; null for the browser's voice. */
  voices: Record<'hu' | 'en', VoiceChoice | null>
  /** Whether they recorded their voice, to be listened to alone. */
  own_voice: boolean
  /** Whom they talk with: a separate model, or the session itself, in a branch of it that answers at
   * `session_effort`. */
  talk_with: TalkWith
  session_effort: Effort
}

/** A sound of the user's own: its id (another once it's replaced) and its file's name. */
export type CustomSound = { id: number; name: string }

/** The sounds the user chose, on all their devices (see `sounds.rs`): a set's id, and their own files
 * for the set `custom`. */
export type Sounds = { set: string; custom: { done: CustomSound | null; approval: CustomSound | null } }

/** A request the backend refused, with its HTTP status (404: what it names is gone). */
export class ApiError extends Error {
  status: number

  constructor(message: string, status: number) {
    super(message)
    this.status = status
  }
}

/** The backend couldn't be reached, or a run's stream broke off or went silent: nothing says the
 * request (or the run) failed, so it may be tried again. */
export class ConnectionLost extends Error {}

/** Whether trying again later may work: the connection, the token, or a proxy or tunnel in between
 * failed, rather than the backend refusing the request. */
export function isTransient(err: unknown): boolean {
  if (err instanceof ConnectionLost) return true
  return err instanceof ApiError && (err.status === 401 || err.status === 408 || err.status === 429 || err.status >= 500)
}

/** How long a run's stream may stay silent before it counts as broken off, in ms: the backend
 * sends a keep-alive every 15 s. */
const SILENCE_MS = 35_000

/** The largest body sent with `keepalive`, in bytes: under the browser's 64 KiB for all of them. */
const KEEPALIVE_MAX_BYTES = 60_000

/** How a run's stream is followed: `signal` drops it (not the run), and `onActivity` hears of
 * everything that comes, keep-alives included. */
export type StreamOptions = { signal?: AbortSignal; onActivity?: () => void }

/** Calls the backend as the signed-in user; paths are relative to wherever the app is served. */
async function call(path: string, init?: RequestInit & { json?: unknown }): Promise<Response> {
  const { json, ...rest } = init ?? {}
  let response: Response
  try {
    response = await session.fetch(`api/${path}`, {
      ...rest,
      headers: json === undefined ? rest.headers : { 'content-type': 'application/json', ...rest.headers },
      body: json === undefined ? rest.body : JSON.stringify(json),
    })
  } catch (err) {
    // fetch fails only when there's no answer (offline, aborted, a dropped connection).
    throw new ConnectionLost(err instanceof Error ? err.message : String(err))
  }
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as { error?: string } | null
    throw new ApiError(body?.error ?? `request failed (${response.status})`, response.status)
  }
  return response
}

async function request<T>(path: string, init?: RequestInit & { json?: unknown }): Promise<T> {
  const response = await call(path, init)
  return (response.status === 204 ? undefined : await response.json()) as T
}

/** Server-sent events, as they come. It doesn't end by itself: it throws `ConnectionLost` when the
 * stream breaks off, or nothing (not even a keep-alive) comes for `SILENCE_MS`. */
async function* serverEvents<T extends { type: string }>(response: Response, onActivity?: () => void): AsyncGenerator<T> {
  const reader = response.body!.pipeThrough(new TextDecoderStream()).getReader()
  let buffer = ''
  let silent = false
  let watchdog: ReturnType<typeof setTimeout> | undefined
  try {
    for (;;) {
      clearTimeout(watchdog)
      watchdog = setTimeout(() => {
        silent = true
        void reader.cancel().catch(() => {})
      }, SILENCE_MS)
      let chunk: ReadableStreamReadResult<string>
      try {
        chunk = await reader.read()
      } catch (err) {
        // A suspended tab's connection is cut ("network error"), or the request was aborted.
        throw new ConnectionLost(err instanceof Error ? err.message : String(err))
      }
      if (chunk.done) break
      onActivity?.()
      buffer += chunk.value.replace(/\r\n/g, '\n')
      let end: number
      while ((end = buffer.indexOf('\n\n')) !== -1) {
        const block = buffer.slice(0, end)
        buffer = buffer.slice(end + 2)
        let type = ''
        const data: string[] = []
        for (const line of block.split('\n')) {
          if (line.startsWith('event:')) type = line.slice(6).trim()
          else if (line.startsWith('data:')) data.push(line.slice(5).replace(/^ /, ''))
        }
        if (!type || data.length === 0) continue
        yield { type, ...JSON.parse(data.join('\n')) } as T
      }
    }
  } finally {
    clearTimeout(watchdog)
    // Also when the page stops reading early: the connection goes with it.
    void reader.cancel().catch(() => {})
  }
  throw new ConnectionLost(silent ? 'the connection went silent' : 'the connection broke off')
}

/** A run's events. Ends after `done`; throws `ConnectionLost` when the stream breaks off before it. */
async function* runEvents(response: Response, onActivity?: () => void): AsyncGenerator<RunEvent> {
  for await (const event of serverEvents<RunEvent>(response, onActivity)) {
    yield event
    if (event.type === 'done') return
  }
}

/** Sends JSON that's to arrive even if the page goes away meanwhile, when it's small enough. */
function sendKept(path: string, method: string, json: unknown) {
  const body = JSON.stringify(json)
  return request<void>(path, {
    method,
    headers: { 'content-type': 'application/json' },
    body,
    keepalive: new Blob([body]).size <= KEEPALIVE_MAX_BYTES,
  })
}

export const api = {
  folders: () => request<Folder[]>('folders'),
  createFolder: (name: string, parentId: number | null) =>
    request<Folder>('folders', { method: 'POST', json: { name, parent_id: parentId } }),
  updateFolder: (id: number, changes: { name?: string; parent_id?: number | null }) =>
    request<Folder>(`folders/${id}`, { method: 'PATCH', json: changes }),
  deleteFolder: (id: number) => request<void>(`folders/${id}`, { method: 'DELETE' }),

  sessions: () => request<Session[]>('sessions'),
  createSession: (
    title: string,
    folderId: number | null,
    model: ModelChoice | null,
    approvals: Approvals = 'normal',
    /** The settings' default when undefined. */
    workInBranches?: boolean,
  ) =>
    request<Session>('sessions', {
      method: 'POST',
      json: { title, folder_id: folderId, ...model, approvals, work_in_branches: workInBranches },
    }),
  /** A new title or a folder saves the session too. */
  updateSession: (
    id: number,
    changes:
      | { title?: string; folder_id?: number | null }
      | ModelChoice
      | { approvals: Approvals }
      | { work_in_branches: boolean }
      | { saved: boolean },
  ) =>
    request<Session>(`sessions/${id}`, { method: 'PATCH', json: changes }),
  deleteSession: (id: number) => request<void>(`sessions/${id}`, { method: 'DELETE' }),

  /** The providers that can answer now. Fails when they can't be asked, which says nothing about
   * whether there are any. */
  providers: () => request<Provider[]>('providers'),

  /** Every message of the session. */
  messages: (sessionId: number) => request<Message[]>(`sessions/${sessionId}/messages`),
  /** A page of the session's messages: the newest ones in the range. A page doesn't start with
   * the results of calls whose reply is before it, so it can be longer than `limit`. */
  messagePage: (sessionId: number, { before, after, limit = PAGE_SIZE }: PageRange = {}) => {
    const query = new URLSearchParams({ limit: String(limit) })
    if (before !== undefined) query.set('before', String(before))
    if (after !== undefined) query.set('after', String(after))
    return request<MessagePage>(`sessions/${sessionId}/messages?${query}`)
  },
  /** Sends a message with the model, with the files attached (by their ids in the file store),
   * and follows the run that answers it. */
  send: async (
    sessionId: number,
    text: string,
    files: string[],
    model: ModelChoice,
    { signal, onActivity }: StreamOptions = {},
  ) =>
    runEvents(
      await call(`sessions/${sessionId}/messages`, { method: 'POST', json: { text, files, ...model }, signal }),
      onActivity,
    ),
  /** Compacts the session with the model, optionally saying what the summary should focus on, and
   * follows the run that does it. */
  compact: async (
    sessionId: number,
    instructions: string,
    model: ModelChoice,
    { signal, onActivity }: StreamOptions = {},
  ) =>
    runEvents(
      await call(`sessions/${sessionId}/compact`, {
        method: 'POST',
        json: { instructions: instructions || undefined, ...model },
        signal,
      }),
      onActivity,
    ),
  /** Follows the session's run from where it is; just `done` when there's none. */
  follow: async (sessionId: number, { signal, onActivity }: StreamOptions = {}) =>
    runEvents(await call(`sessions/${sessionId}/events`, { signal }), onActivity),
  stop: (sessionId: number) => request<void>(`sessions/${sessionId}/stop`, { method: 'POST' }),
  /** Chooses the tier of an auto model's next request in the session; null takes it back. */
  setPhase: (sessionId: number, next: Tier | null) =>
    request<void>(`sessions/${sessionId}/phase`, { method: 'PUT', json: { next } }),
  /** Answers the tool call the run waits on; declining may say what to do instead. */
  approve: (sessionId: number, call: string, approve: boolean, message?: string) =>
    request<void>(`sessions/${sessionId}/approval`, {
      method: 'POST',
      json: { call, approve, message },
    }),

  /** The messages the session's queue holds, in the order they're sent. */
  queue: (sessionId: number) => request<Queued[]>(`sessions/${sessionId}/queue`),
  /** Queues a message (or a compaction) to send with the model once the run ends; `sent` says
   * the session had no run, so the queue was sent on at once: the page follows its run. */
  enqueue: (sessionId: number, kind: Queued['kind'], text: string, model: ModelChoice, files: string[] = []) =>
    request<{ item: Queued; sent: boolean }>(`sessions/${sessionId}/queue`, {
      method: 'POST',
      json: { kind, text, files, ...model },
    }),
  dequeue: (sessionId: number, item: number) =>
    request<void>(`sessions/${sessionId}/queue/${item}`, { method: 'DELETE' }),
  /** Sends a queued message at once, stopping the run that goes on; the page follows its run. */
  sendQueuedNow: (sessionId: number, item: number) =>
    request<void>(`sessions/${sessionId}/queue/${item}/send`, { method: 'POST' }),

  /** The packages' UIs the session's replies show. */
  uis: (sessionId: number) => request<PackageUi[]>(`sessions/${sessionId}/uis`),
  /** Gives the user's answer of a UI, which is sent as their message; `sent` says the session had no
   * run, so it was sent at once: the page follows its run. Otherwise it waits in the queue. */
  answerUi: (sessionId: number, ui: number, result: unknown) =>
    request<{ sent: boolean }>(`sessions/${sessionId}/uis/${ui}/answer`, { method: 'POST', json: { result } }),

  /** The session's folded parts. */
  folds: (sessionId: number) => request<{ folds: Fold[] }>(`sessions/${sessionId}/folds`),
  /** Gives the model all of a folded part again; the answer is how full the context is then. */
  unfold: (sessionId: number, number: number) =>
    request<ContextSize>(`sessions/${sessionId}/folds/${number}/unfold`, { method: 'POST' }),

  /** What the user was writing in the session (or, with null, for a new one), kept for any device. */
  draft: (sessionId: number | null) =>
    request<{ text: string }>(sessionId === null ? 'draft' : `sessions/${sessionId}/draft`),
  /** Saves with `keepalive` when the text is small enough, so it still goes out while the page
   * unloads (the browser lets such requests carry at most 64 KiB, all of them together). */
  saveDraft: (sessionId: number | null, text: string) =>
    sendKept(sessionId === null ? 'draft' : `sessions/${sessionId}/draft`, 'PUT', { text }),

  /** The voice conversation beside a session. */
  voice: {
    /** Its events after the one given, or from where the draft written now starts, then as they
     * happen. */
    events: async (sessionId: number, after: number | undefined, { signal, onActivity }: StreamOptions = {}) =>
      serverEvents<VoiceStreamEvent>(
        await call(`sessions/${sessionId}/voice/events${after === undefined ? '' : `?after=${after}`}`, { signal }),
        onActivity,
      ),
    /** All its events, from the first on. */
    history: (sessionId: number) => request<VoiceEvent[]>(`sessions/${sessionId}/voice/history`),
    /** A page of what was said before the event given, only what the panel shows of it. */
    thread: (sessionId: number, before: number) =>
      request<{ events: VoiceEvent[]; has_more: boolean }>(`sessions/${sessionId}/voice/thread?before=${before}`),
    /** What a call was sent. */
    request: (sessionId: number, callId: number, signal?: AbortSignal) =>
      request<VoiceRequest>(`sessions/${sessionId}/voice/calls/${callId}`, { signal }),
    /** A phrase the user said; sent again with the same key, it's kept once. */
    heard: (sessionId: number, phrase: { key: string; text: string; language?: string; timing: VoiceTiming }) =>
      sendKept(`sessions/${sessionId}/voice/heard`, 'POST', phrase),
    /** What a call took as not for it was: the next turn answers it. */
    forMe: (sessionId: number, call: number, key: string) =>
      request<void>(`sessions/${sessionId}/voice/calls/${call}/for-me`, { method: 'POST', json: { key } }),
    /** The user goes on speaking, or typing in the draft: cancels the calls that run, and the action. */
    cancel: (sessionId: number, by: 'speech' | 'edit') =>
      request<void>(`sessions/${sessionId}/voice/cancel`, { method: 'POST', json: { by } }),
    /** Stops an action alone. */
    cancelAction: (sessionId: number, action: number, by: 'user' | 'left') =>
      sendKept(`sessions/${sessionId}/voice/actions/${action}/cancel`, 'POST', { by }),
    /** The user's turn is over: starts the calls there's something to do for. The draft is sent with
     * the model, if they said to. */
    turn: (sessionId: number, model: ModelChoice) =>
      request<void>(`sessions/${sessionId}/voice/turn`, { method: 'POST', json: model }),
    /** The draft as the user edited it; `base` is the event that set the one they edited. */
    saveDraft: (sessionId: number, text: string, base: number | null) =>
      sendKept(`sessions/${sessionId}/voice/draft`, 'PUT', { text, base }),
    /** Sends the draft as the user's message, as `enqueue` does. */
    send: (sessionId: number, model: ModelChoice) =>
      request<{ item: Queued; sent: boolean }>(`sessions/${sessionId}/voice/send`, { method: 'POST', json: model }),
    /** The speech-to-text providers with models that are ready, for the settings. */
    recognizers: () => request<RecognizerProvider[]>('voice/recognizers'),
    /** The one chosen in the settings; null for the browser's own. */
    recognizer: () => request<ChosenRecognizer | null>('voice/recognizer'),
    preferences: () => request<VoicePreferences>('voice/preferences'),
    /** Changes what's given, also of the voices. */
    prefer: (changes: Partial<Omit<VoicePreferences, 'voices' | 'own_voice'> & { voices: Partial<VoicePreferences['voices']> }>) =>
      request<VoicePreferences>('voice/preferences', { method: 'PATCH', json: changes }),
    /** The recording of the user's voice, as a WAV file. */
    ownVoice: async () => (await call('voice/own')).blob(),
    /** Keeps one, in place of the one before: 16-bit samples, 16,000 a second. */
    keepOwnVoice: (samples: Int16Array<ArrayBuffer>) =>
      request<{ seconds: number }>('voice/own', { method: 'PUT', body: new Blob([samples]) }),
    deleteOwnVoice: () => request<void>('voice/own', { method: 'DELETE' }),
    /** The text-to-speech providers with voices that are ready, for the settings. */
    voices: () => request<VoiceProvider[]>('voice/voices'),
    /** A sentence in the voice the user chose for the language, as a WAV file. */
    speak: async (language: 'hu' | 'en', text: string, signal: AbortSignal) =>
      (await call('voice/speak', { method: 'POST', json: { language, text }, signal })).arrayBuffer(),
    /** A call's answer began to be read aloud, `waited` ms ago; sent again with the same key, it's kept
     * once. */
    speaking: (
      sessionId: number,
      start: { key: string; call: number; language: 'hu' | 'en'; voice: VoiceChoice | null; waited: number },
    ) => sendKept(`sessions/${sessionId}/voice/speaking`, 'POST', start),
    speakingPaused: (
      sessionId: number,
      key: string,
      pause: { number: number; ms: number; heard: string; by?: VoiceCut; waited: number },
    ) => sendKept(`sessions/${sessionId}/voice/speaking/${key}/pauses`, 'POST', pause),
    speakingEnded: (sessionId: number, key: string, end: { text: string; by?: VoiceCut; error?: string; waited: number }) =>
      sendKept(`sessions/${sessionId}/voice/speaking/${key}/end`, 'POST', end),
  },

  /** The sounds the user chose; each change gives them as they are after it. */
  sounds: (signal?: AbortSignal) => request<Sounds>('sounds', { signal }),
  chooseSounds: (set: string) => request<Sounds>('sounds', { method: 'PUT', json: { set } }),
  uploadSound: (kind: 'done' | 'approval', file: File) =>
    request<Sounds>(`sounds/custom/${kind}?${new URLSearchParams({ name: file.name })}`, {
      method: 'PUT',
      headers: { 'content-type': 'application/octet-stream' },
      body: file,
    }),
  deleteSound: (kind: 'done' | 'approval') => request<Sounds>(`sounds/custom/${kind}`, { method: 'DELETE' }),
  customSound: async (kind: 'done' | 'approval') => (await call(`sounds/custom/${kind}`)).arrayBuffer(),

  /** The model routes, with where each is: its active entry, the limits reached, and why it's stopped. */
  routes: () => request<RouteView[]>('routes'),
  createRoute: (route: RouteDraft) => request<RouteView>('routes', { method: 'POST', json: route }),
  updateRoute: (id: number, route: RouteDraft) => request<RouteView>(`routes/${id}`, { method: 'PUT', json: route }),
  deleteRoute: (id: number) => request<void>(`routes/${id}`, { method: 'DELETE' }),
  /** Goes on with the route's next entry, while the one in use is at its usage limit. */
  continueRoute: (id: number) => request<RouteView>(`routes/${id}/continue`, { method: 'POST' }),
  /** Back to the first entry. */
  restartRoute: (id: number) => request<RouteView>(`routes/${id}/continue`, { method: 'DELETE' }),
  autoModels: () => request<AutoModel[]>('auto-models'),
  createAutoModel: (auto: AutoModelDraft) => request<AutoModel>('auto-models', { method: 'POST', json: auto }),
  updateAutoModel: (id: number, auto: AutoModelDraft) =>
    request<AutoModel>(`auto-models/${id}`, { method: 'PUT', json: auto }),
  deleteAutoModel: (id: number) => request<void>(`auto-models/${id}`, { method: 'DELETE' }),

  settings: () => request<Settings>('settings'),
  /** Changes the settings given; the others stay. */
  updateSettings: (changes: Partial<Settings>) =>
    request<Settings>('settings', { method: 'PATCH', json: changes }),
}

/** The text of a message's text blocks. */
export function messageText(message: Pick<Message, 'content'>): string {
  return message.content
    .filter(
      (block): block is TextBlock =>
        block.type === 'text' && !block.approvals && !block.compaction && !block.kept && !block.side_job,
    )
    .map((block) => block.text)
    .join('\n\n')
}

/** Whether it's only the results of the reply's tool calls, not something the user wrote. */
export function isToolResults(message: Pick<Message, 'role' | 'content'>): boolean {
  return (
    message.role === 'user' &&
    message.content.length > 0 &&
    message.content.every((block) => block.type === 'tool_result')
  )
}

/** The tool calls' results, by call id. */
export function toolResults(messages: Pick<Message, 'content'>[]): Map<string, ToolResultBlock> {
  const results = new Map<string, ToolResultBlock>()
  for (const message of messages) {
    for (const block of message.content) {
      if (block.type === 'tool_result') results.set(block.tool_use_id, block)
    }
  }
  return results
}

/** A run's reply as it comes: text and thinking run on until another kind of block comes. */
export function addToReply(blocks: ContentBlock[], event: RunEvent): ContentBlock[] {
  const last = blocks.at(-1)
  if (event.type === 'text') {
    return last?.type === 'text'
      ? [...blocks.slice(0, -1), { type: 'text', text: last.text + event.text }]
      : [...blocks, { type: 'text', text: event.text }]
  }
  if (event.type === 'thinking') {
    return last?.type === 'thinking'
      ? [
          ...blocks.slice(0, -1),
          { type: 'thinking', thinking: last.thinking + event.thinking },
        ]
      : [...blocks, { type: 'thinking', thinking: event.thinking }]
  }
  if (event.type === 'tool_use') {
    return [...blocks, { type: 'tool_use', id: event.id, name: event.name, input: event.input }]
  }
  return blocks
}

/** Where a subagent's session is, as the session list has it: null when it isn't a subagent. */
export function subagentStatus(session: Session): SubagentStatus | null {
  if (session.parent_id === null) return null
  if (session.running) return session.waiting ? 'waiting_for_approval' : 'running'
  switch (session.last_end) {
    case null:
      return 'starting'
    case 'end_turn':
      return 'done'
    // A run that was going on when the agent restarted never ended.
    case 'stopped':
    case 'running':
      return 'stopped'
    default:
      return 'failed'
  }
}
