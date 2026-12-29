import type { Tone } from '@brxsys/ui-kit'
import { session } from './session'

export type Folder = { id: number; parent_id: number | null; name: string; created_at: string }

export type Board = {
  id: number
  folder_id: number | null
  name: string
  description: string
  color: Tone
  created_at: string
}

export type Column = { id: number; board_id: number; name: string; position: number; done: boolean }

export type TaskType = { id: number; board_id: number; name: string; color: Tone; icon: string; position: number }

/** How a task's type looks; tasks carry it, as they can be on any board. */
export type TypeLook = { type_name: string; type_color: Tone; type_icon: string }

/** A task as the board shows it. */
export type TaskCard = TypeLook & {
  id: number
  board_id: number
  column_id: number
  parent_id: number | null
  parent_title: string | null
  /** The colour of the parent's type, which may be another board's. */
  parent_type_color: Tone | null
  type_id: number
  position: number
  title: string
  created_by: string
  created_at: string
  updated_at: string
  subtasks: number
  subtasks_done: number
  comments: number
  attachments: number
  /** Tasks it depends on that aren't done. */
  waiting_on: number
  /** Why it's flagged (an automation failed), if it is. */
  flag: string | null
  /** An automation runs for it. */
  automated: boolean
}

/** Another task, as a task links to it. */
export type TaskRef = TypeLook & {
  id: number
  title: string
  type_id: number
  board_id: number
  board_name: string
  column_name: string
  done: boolean
  /** Tasks it depends on that aren't done. */
  waiting_on: number
}

export type Comment = {
  id: number
  task_id: number
  author: string
  body: string
  created_at: string
  updated_at: string
}

export type Attachment = {
  id: number
  task_id: number
  filename: string
  content_type: string
  size: number
  uploaded_by: string
  created_at: string
}

export type TaskDetail = TypeLook & {
  id: number
  board_id: number
  column_id: number
  parent_id: number | null
  type_id: number
  position: number
  title: string
  description: string
  created_by: string
  created_at: string
  updated_at: string
  board_name: string
  column_name: string
  done: boolean
  parent: TaskRef | null
  subtasks: TaskRef[]
  depends_on: TaskRef[]
  blocks: TaskRef[]
  comments: Comment[]
  attachments: Attachment[]
  /** Text values by name, which the kanban gives no meaning. */
  metadata: Record<string, string>
  /** The kinds of task its board has. */
  types: TaskType[]
  /** Why it's flagged (an automation failed), if it is. */
  flag: string | null
}

/** A page of another package that tasks can have as a tab (see kanban/task-view-api). */
export type PackageView = {
  package: string
  name: string
  title: string
  icon: string
  path: string
  /** The metadata a task must have for it. */
  needs: string[]
  /** It has the whole page while it's open. */
  wide: boolean
}

export type RunStatus = 'running' | 'succeeded' | 'failed' | 'stopped'
/** queued: waits for a free agent; waiting: its agent stopped without reporting (e.g. asks). */
export type StepStatus = 'queued' | 'running' | 'waiting' | 'succeeded' | 'failed' | 'stopped'

/** A step of a run: one round of a pipeline node, with its session in the agent, or its run in the scripts package. */
export type RunStep = {
  id: number
  run_id: number
  node_id: number
  name: string
  round: number
  kind: 'agent' | 'script'
  status: StepStatus
  /** The agent package, once started. */
  agent: string | null
  session_id: number | null
  /** The session was deleted from the agent (the task was closed). */
  session_removed: boolean
  /** A script step's scripts package and run, once started. */
  script_package: string | null
  script_run_id: number | null
  summary: string
  /** How many times the watchdog told it to go on. */
  nudges: number
  created_at: string
  started_at: string | null
  ended_at: string | null
}

/** The scripts a script step can run, from the scripts package; `available` is false when it isn't there. */
export type ScriptsToPick = {
  package: string
  available: boolean
  scripts: { name: string; description?: string; error?: string; timeout_s?: number }[]
  /** What the params' strings may say, filled in as the step starts. */
  placeholders: string[]
  error?: string
}

/** A run of a column's pipeline for a task. */
export type Run = {
  id: number
  task_id: number
  column_id: number
  column_name: string
  username: string
  status: RunStatus
  reason: string
  started_at: string
  ended_at: string | null
  steps: RunStep[]
}

export type Tree = { folders: Folder[]; boards: Board[] }
export type BoardView = { board: Board; columns: Column[]; types: TaskType[]; tasks: TaskCard[] }

/** What a pipeline's node is: where a run starts, an agent step, a join of links, or an end. */
export type NodeKind = 'start' | 'agent' | 'script' | 'join' | 'move' | 'fail'

/** What a node has set for its kind; the backend fills in every field of the kind. */
export type NodeConfig = {
  /** Agent steps: what the agent should do; it gets a link to the task first. */
  prompt?: string
  color?: Tone
  icon?: string
  /** One of the agent's models by name; empty is its default. */
  model?: string
  approvals?: 'ask' | 'relaxed'
  /** How many times the step may run in one run, e.g. round a feedback loop. */
  max_rounds?: number
  /** How many times the watchdog may tell a step that stopped without reporting to go on; 0 is off. */
  max_nudges?: number
  /** Script steps: the script's name, its params (strings may hold placeholders) and a timeout overriding the script's. */
  script?: string
  params?: Record<string, unknown>
  timeout_s?: number | null
  /** Join: go on when all links coming in have arrived, or any one. */
  mode?: 'all' | 'any'
  /** Move: whether the run ends as succeeded or failed. */
  outcome?: 'success' | 'failure'
}

export type PipelineNode = {
  id: number
  kind: NodeKind
  name: string
  /** Where it is on the editor's canvas. */
  x: number
  y: number
  config: NodeConfig
  /** Move nodes: the column the task goes to. */
  target_column_id: number | null
}

/** A link from one of a node's outputs (`port`) into another node. */
export type PipelineEdge = { from: number; port: string; to: number }

/** A column's pipeline; one never saved is empty and enabled. */
export type Pipeline = {
  column_id: number
  nodes: PipelineNode[]
  edges: PipelineEdge[]
  updated_at: string | null
}

/** The pipeline a run follows: a copy from when it started, which later edits don't change. */
export type RunPipeline = { nodes: RunPipelineNode[]; edges: PipelineEdge[] }
export type RunPipelineNode = PipelineNode & {
  /** Move nodes: what the column was called, as it may be gone. */
  target_column_name?: string | null
}

/** A node as saved: `key` names it in the links (a saved node's id, as text, or a new key). */
export type NodeInput = Omit<PipelineNode, 'id'> & { id: number | null; key: string }

export type PipelineInput = {
  nodes: NodeInput[]
  edges: { from: string; port: string; to: string }[]
}

/** The kanban's own settings, for every board. A limit of `null` is no limit. */
export type Settings = {
  /** Agent sessions automations may run at once, in total. */
  max_agents: number | null
  /** …for the tasks of any one board. */
  max_agents_per_board: number | null
  /** …for any one task. */
  max_agents_per_task: number | null
  updated_at: string
}

export type AgentLimits = Pick<Settings, 'max_agents' | 'max_agents_per_board' | 'max_agents_per_task'>

export type BoardEvent = {
  id: number
  board_id: number | null
  task_id: number | null
  kind: string
  summary: string
  data: Record<string, unknown>
  actor: string
  at: string
}

/** Events, newest first, and whether the server has older ones. */
export type EventPage = { events: BoardEvent[]; more: boolean }

/** How many of a task's events are asked for at once. */
const EVENT_PAGE = 200

/** Calls the backend as the signed-in user; paths are relative to wherever the app is served. */
async function request<T>(path: string, init?: RequestInit & { json?: unknown }): Promise<T> {
  const { json, ...rest } = init ?? {}
  const response = await session.fetch(`api/${path}`, {
    ...rest,
    headers: json === undefined ? rest.headers : { 'content-type': 'application/json', ...rest.headers },
    body: json === undefined ? rest.body : JSON.stringify(json),
  })
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as { error?: string } | null
    throw new Error(body?.error ?? `request failed (${response.status})`)
  }
  return (response.status === 204 ? undefined : await response.json()) as T
}

const post = <T>(path: string, json?: unknown) => request<T>(path, { method: 'POST', json: json ?? {} })
const patch = <T>(path: string, json: unknown) => request<T>(path, { method: 'PATCH', json })
const del = (path: string) => request<void>(path, { method: 'DELETE' })

export const api = {
  tree: () => request<Tree>('tree'),
  createFolder: (name: string, parentId: number | null) => post<Folder>('folders', { name, parent_id: parentId }),
  updateFolder: (id: number, changes: { name?: string; parent_id?: number | null }) =>
    patch<Folder>(`folders/${id}`, changes),
  deleteFolder: (id: number) => del(`folders/${id}`),

  board: (id: number) => request<BoardView>(`boards/${id}`),
  createBoard: (name: string, folderId: number | null) => post<Board>('boards', { name, folder_id: folderId }),
  updateBoard: (
    id: number,
    changes: { name?: string; description?: string; color?: Tone; folder_id?: number | null },
  ) => patch<Board>(`boards/${id}`, changes),
  deleteBoard: (id: number) => del(`boards/${id}`),
  addColumn: (boardId: number, name: string) => post<Column>(`boards/${boardId}/columns`, { name }),
  updateColumn: (id: number, changes: { name?: string; done?: boolean }) => patch<Column>(`columns/${id}`, changes),
  moveColumn: (id: number, index: number) => post<Column[]>(`columns/${id}/move`, { index }),
  deleteColumn: (id: number) => del(`columns/${id}`),

  createType: (boardId: number, name: string, color: Tone, icon: string) =>
    post<TaskType>(`boards/${boardId}/task-types`, { name, color, icon }),
  updateType: (id: number, changes: { name?: string; color?: Tone; icon?: string }) =>
    patch<TaskType>(`task-types/${id}`, changes),
  deleteType: (id: number) => del(`task-types/${id}`),

  task: (id: number) => request<TaskDetail>(`tasks/${id}`),
  searchTasks: (q: string) => request<TaskRef[]>(`tasks?q=${encodeURIComponent(q)}&limit=12`),
  createTask: (task: { board_id: number; column_id?: number; title: string; type_id?: number; parent_id?: number }) =>
    post<TaskDetail>('tasks', task),
  updateTask: (
    id: number,
    changes: { title?: string; description?: string; type_id?: number; parent_id?: number | null },
  ) => patch<TaskDetail>(`tasks/${id}`, changes),
  moveTask: (id: number, columnId: number, index: number) =>
    post<TaskDetail>(`tasks/${id}/move`, { column_id: columnId, index }),
  deleteTask: (id: number) => del(`tasks/${id}`),
  addDependency: (id: number, dependsOn: number) => post<void>(`tasks/${id}/dependencies`, { depends_on: dependsOn }),
  removeDependency: (id: number, dependsOn: number) => del(`tasks/${id}/dependencies/${dependsOn}`),

  comment: (taskId: number, body: string) => post<Comment>(`tasks/${taskId}/comments`, { body }),
  updateComment: (id: number, body: string) => patch<Comment>(`comments/${id}`, { body }),
  deleteComment: (id: number) => del(`comments/${id}`),

  /** Uploads a file to a task; the result's id is linked as `api/attachments/<id>`. */
  upload: (taskId: number, file: File) =>
    file.size > MAX_UPLOAD_BYTES
      ? Promise.reject(tooLarge(file))
      : request<Attachment>(`tasks/${taskId}/attachments?filename=${encodeURIComponent(file.name || 'pasted')}`, {
          method: 'POST',
          headers: { 'content-type': file.type || 'application/octet-stream' },
          body: file,
        }),
  deleteAttachment: (id: number) => del(`attachments/${id}`),

  setMetadata: (taskId: number, name: string, value: string) =>
    request<void>(`tasks/${taskId}/metadata/${encodeURIComponent(name)}`, { method: 'PUT', json: { value } }),
  removeMetadata: (taskId: number, name: string) => del(`tasks/${taskId}/metadata/${encodeURIComponent(name)}`),

  /** Null while the kanban doesn't know them, right after it started. */
  taskViews: () => request<PackageView[] | null>('task-views'),

  runs: (taskId: number) => request<Run[]>(`tasks/${taskId}/runs`),
  /** A run with its pipeline, which the task's list leaves out. */
  run: (id: number) => request<Run & { pipeline: RunPipeline }>(`runs/${id}`),
  /** Starts the pipeline of the task's column again, from the beginning. */
  runAgain: (taskId: number) => post<Run>(`tasks/${taskId}/runs`),
  stopRun: (id: number) => post<void>(`runs/${id}/stop`),
  clearFlag: (taskId: number) => del(`tasks/${taskId}/flag`),

  scripts: () => request<ScriptsToPick>('scripts'),
  pipelines: (boardId: number) => request<Pipeline[]>(`boards/${boardId}/pipelines`),
  savePipeline: (columnId: number, pipeline: PipelineInput) =>
    request<Pipeline>(`columns/${columnId}/pipeline`, { method: 'PUT', json: pipeline }),

  settings: () => request<Settings>('settings'),
  updateSettings: (changes: Partial<AgentLimits>) => patch<Settings>('settings', changes),

  events: (boardId: number) => request<BoardEvent[]>(`events?board_id=${boardId}&limit=50`),
  /** A page of a task's events, newest first: the latest, or those before an event. */
  taskEvents: async (taskId: number, before?: number): Promise<EventPage> => {
    const from = before === undefined ? '' : `&before=${before}`
    // One more than the page has, to know whether there are more.
    const events = await request<BoardEvent[]>(`events?task_id=${taskId}&limit=${EVENT_PAGE + 1}${from}`)
    return { events: events.slice(0, EVENT_PAGE), more: events.length > EVENT_PAGE }
  },
}

/** The largest file a task takes, as the backend's `MAX_SIZE`: 200 MiB. */
export const MAX_UPLOAD_BYTES = 200 * 1024 * 1024

/** Said before uploading a file the backend would refuse anyway. */
function tooLarge(file: File) {
  return new Error(`“${file.name || 'The file'}” is too large: files can be at most ${MAX_UPLOAD_BYTES / 1024 / 1024} MB.`)
}

/** Uploads a file to a task like `api.upload`, telling how far it got (0 to 1) as it goes. */
export async function uploadWithProgress(taskId: number, file: File, onProgress: (done: number) => void): Promise<Attachment> {
  if (file.size > MAX_UPLOAD_BYTES) throw tooLarge(file)
  const token = await session.token()
  return new Promise((resolve, reject) => {
    // fetch can't tell upload progress; XMLHttpRequest can.
    const xhr = new XMLHttpRequest()
    xhr.open('POST', `api/tasks/${taskId}/attachments?filename=${encodeURIComponent(file.name || 'pasted')}`)
    if (token) xhr.setRequestHeader('Authorization', `Bearer ${token}`)
    xhr.setRequestHeader('content-type', file.type || 'application/octet-stream')
    xhr.upload.onprogress = (event) => event.lengthComputable && onProgress(event.loaded / event.total)
    const body = () => {
      try {
        return JSON.parse(xhr.responseText) as Attachment & { error?: string }
      } catch {
        return null
      }
    }
    xhr.onload = () => {
      const parsed = body()
      if (xhr.status >= 200 && xhr.status < 300 && parsed) resolve(parsed)
      else reject(new Error(parsed?.error ?? `upload failed (${xhr.status})`))
    }
    xhr.onerror = () => reject(new Error('the upload failed'))
    xhr.send(file)
  })
}

/** How Markdown links to an attachment, and how to tell such a link. */
export const attachmentUrl = (id: number) => `api/attachments/${id}`
export const attachmentId = (url: string | undefined) => {
  const match = /^(?:\.\/)?api\/attachments\/(\d+)$/.exec(url ?? '')
  return match ? Number(match[1]) : null
}

/** An attachment's bytes as a blob URL, fetched with the user's token; kept for the page's life. */
const blobs = new Map<number, Promise<string>>()
export function attachmentBlob(id: number): Promise<string> {
  let url = blobs.get(id)
  if (!url) {
    url = session.fetch(attachmentUrl(id)).then(async (response) => {
      if (!response.ok) throw new Error(`couldn't load the file (${response.status})`)
      return URL.createObjectURL(await response.blob())
    })
    url.catch(() => blobs.delete(id))
    blobs.set(id, url)
  }
  return url
}

export type StreamMessage =
  /** The stream is up: anything from now on comes through it. Reload. */
  | { type: 'ready' }
  | { type: 'event'; event: BoardEvent }
  /** The tabs other packages add to tasks changed. */
  | { type: 'views' }
  /** Events were missed: reload. */
  | { type: 'resync' }

/**
 * Follows every event until `signal` aborts, reconnecting when the stream breaks off.
 * Every (re)connect starts with `ready`, so the caller reloads then and misses nothing.
 */
export async function watch(
  onMessage: (message: StreamMessage) => void,
  onStatus: (live: boolean) => void,
  signal: AbortSignal,
) {
  let retryMs = 1000
  while (!signal.aborted) {
    try {
      const response = await session.fetch('api/events/stream', { signal })
      if (!response.ok || !response.body) throw new Error(`stream failed (${response.status})`)
      const reader = response.body.pipeThrough(new TextDecoderStream()).getReader()
      let buffer = ''
      for (;;) {
        const { value, done } = await reader.read()
        if (done) break
        buffer += value.replace(/\r\n/g, '\n')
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
          if (type === 'ready') {
            retryMs = 1000
            onStatus(true)
            onMessage({ type: 'ready' })
          } else if (type === 'resync' || type === 'views') onMessage({ type })
          else if (type === 'event') onMessage({ type: 'event', event: JSON.parse(data.join('\n')) })
        }
      }
    } catch {
      // Aborted, or the connection failed: retried below unless aborted.
    }
    if (signal.aborted) return
    onStatus(false)
    await new Promise((resolve) => setTimeout(resolve, retryMs))
    retryMs = Math.min(retryMs * 2, 30_000)
  }
}
