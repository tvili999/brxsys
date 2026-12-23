import { createContext } from 'react'
import type { ContentBlock, Message, PackageUi } from '../api'
import { isToolResults } from '../api'
import type { MarkdownNode } from './files'

/** UIs of packages in the agent's replies: a link to `brx-ui:<id>` shows one (see `uis.rs`). */

/** The tool that makes them. */
const CREATE_TOOL = 'ui_create'

/** The UIs of the session shown, for the replies that link them. */
export type UisInfo = {
  /** By id; null while they aren't loaded. */
  uis: ReadonlyMap<number, PackageUi> | null
  /** A reply links one that isn't among them: it may have just been made. */
  onMissing: (id: number) => void
  /** Gives the user's answer; rejects when it's refused. */
  onAnswer: (id: number, result: unknown) => Promise<void>
}

/** Null where there are none, e.g. in a subagent's conversation. */
export const UisContext = createContext<UisInfo | null>(null)

/** The id in a link to a UI, else null. */
export function uiId(url: string | undefined | null): number | null {
  const id = /^brx-ui:(\d{1,15})$/.exec(url ?? '')
  return id ? Number(id[1]) : null
}

/**
 * A remark plugin marking the links to UIs that are alone in their paragraph, which show as a
 * block, with a `data-alone` property.
 */
export function markAloneUis() {
  const visit = (node: MarkdownNode & { value?: string; data?: { hProperties?: Record<string, unknown> } }) => {
    if (node.type === 'paragraph') {
      const said = (node.children ?? []).filter(
        (child: MarkdownNode & { value?: string }) => child.type !== 'text' || child.value?.trim(),
      )
      const [only] = said as (typeof node)[]
      if (said.length === 1 && (only.type === 'linkReference' || (only.type === 'link' && uiId(only.url) !== null))) {
        only.data = { ...only.data, hProperties: { ...only.data?.hProperties, dataAlone: '' } }
      }
    }
    node.children?.forEach(visit)
  }
  return visit
}

/** Whether a link goes to a UI, or means to: `brx-ui:x` is no UI, and nothing else either. */
export const isUiLink = (url: string | undefined | null) => /^brx-ui:/i.test(url ?? '')

/** The end of a text that breaks off in a reference to a UI. What it points at may not be there yet,
 * so it can still turn out to be another link, or no link at all. */
const HALF_REFERENCE = (() => {
  const label = String.raw`\[((?:\\.|[^[\]\\\n])*)\]`
  // As much of `brx-ui:12` as there is, or all of it with as much of a title as there is.
  const start = String.raw`(?:b|br|brx|brx-|brx-u|brx-ui|brx-ui:\d*)?`
  const title = String.raw`(?:"(?:\\.|[^"\\\n])*(?:\\|"[ \t]*)?|'(?:\\.|[^'\\\n])*(?:\\|'[ \t]*)?|\((?:\\.|[^()\\\n])*(?:\\|\)[ \t]*)?)`
  const target = String.raw`[ \t]*<?(?:${start}|brx-ui:\d+>?(?:[ \t]+${title}?)?)`
  return {
    /** `[label]: brx-u`, a line of its own. */
    definition: new RegExp(String.raw`(^|\n) {0,3}${label}:${target}$`),
    /** `[text](brx-u`; not an image, nor an escaped bracket. */
    link: new RegExp(String.raw`(^|[^!\\])${label}\(${target}$`),
    /** `<brx-u`. */
    autolink: new RegExp(String.raw`(^|[^\\])<${start}$`),
  }
})()

/** Whether the end of a Markdown text is in code: a fence or a code span that's still open. */
function endsInCode(markdown: string): boolean {
  let fence: string | null = null
  const lines = markdown.split('\n')
  for (const line of lines) {
    const mark = /^\s*(```|~~~)/.exec(line)?.[1] ?? null
    if (fence === null) fence = mark
    else if (mark === fence) fence = null
  }
  return fence !== null || (lines[lines.length - 1].match(/`/g)?.length ?? 0) % 2 === 1
}

/** A reply still being written, without a reference that breaks off at its end, so that it doesn't
 * flash by: a link leaves its text, the others nothing. */
export function withoutHalfReference(markdown: string): string {
  const { definition, link, autolink } = HALF_REFERENCE
  const without = definition.test(markdown)
    ? markdown.replace(definition, '$1')
    : link.test(markdown)
      ? markdown.replace(link, '$1$2')
      : markdown.replace(autolink, '$1')
  return without === markdown || endsInCode(markdown) ? markdown : without
}

/** `[text](brx-ui:1)`, maybe with a title; `[label]: brx-ui:1`; `<brx-ui:1>`. */
const LINK = /\]\(\s*<?brx-ui:(\d+)>?(?:\s[^)\n]*)?\)|\]:\s*<?brx-ui:(\d+)\b|<brx-ui:(\d+)>/g

/** The ids of the UIs a reply's Markdown links, outside code. The backend does the same to tell
 * which UIs a reply shows (`linked` in `uis.rs`): keep them alike. */
export function linkedUis(markdown: string): Set<number> {
  let fence: string | null = null
  const lines: string[] = []
  for (const line of markdown.split('\n')) {
    const mark = /^\s*(```|~~~)/.exec(line)?.[1] ?? null
    if (fence) {
      if (mark === fence) fence = null
    } else if (mark) fence = mark
    else lines.push(line)
  }
  const text = lines.join('\n').replace(/`[^`\n]+`/g, '')
  return new Set([...text.matchAll(LINK)].map((link) => Number(link[1] ?? link[2] ?? link[3])))
}

/**
 * The UIs made in a turn that its replies never link, by the id of the turn's last reply, which they
 * show below, so that none is lost. A turn is what the agent says and does between two messages of
 * the user's; the last one is left out while it goes on (`running`).
 */
export function unlinkedUis(
  messages: Message[],
  uis: ReadonlyMap<number, PackageUi> | null,
  running: boolean,
): Map<number, PackageUi[]> {
  const below = new Map<number, PackageUi[]>()
  if (!uis || uis.size === 0) return below
  const byCall = new Map([...uis.values()].map((ui) => [ui.call_id, ui]))
  let made: PackageUi[] = []
  let linked = new Set<number>()
  let last: number | null = null
  const endTurn = () => {
    const lost = made.filter((ui) => !linked.has(ui.id))
    if (last !== null && lost.length > 0) below.set(last, lost)
    made = []
    linked = new Set()
    last = null
  }
  for (const message of messages) {
    if (message.role === 'user') {
      // A run compacts in the middle of its turn too.
      if (!isToolResults(message) && !message.content.some(isCompaction)) endTurn()
      continue
    }
    last = message.id
    for (const block of message.content) {
      if (block.type === 'text') for (const id of linkedUis(block.text)) linked.add(id)
      if (block.type !== 'tool_use' || block.name !== CREATE_TOOL) continue
      const ui = byCall.get(block.id)
      if (ui) made.push(ui)
    }
  }
  if (!running) endTurn()
  return below
}

const isCompaction = (block: ContentBlock) => block.type === 'text' && !!block.compaction
