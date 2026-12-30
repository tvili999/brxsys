// A merge request: the changes of one of its versions, with the discussions at their lines.

import { h, send, time } from './dom.js'
import { merging } from './merging.js'

/** With more files than this they're closed at first. */
const MANY_FILES = 30

/** The files whoever looks at it opened or closed, so that it stays when it's drawn again. */
const toggled = new Map()

export async function mergeRequest(_, [project, iid, version], refresh) {
  const path = `mock/projects/${encodeURIComponent(project)}/merge_requests/${encodeURIComponent(iid)}`
  const query = version ? `?version=${encodeURIComponent(version)}` : ''
  const data = await send('GET', path + query)
  const newest = data.all_versions.at(-1).id
  const number = (id) => data.all_versions.findIndex((it) => it.id === id) + 1
  const here = `#/mr/${encodeURIComponent(project)}/${iid}`

  const error = h('span', { class: 'bad', role: 'alert' })
  const change = async (method, address, body) => {
    try {
      await send(method, address, body)
      error.textContent = ''
      refresh()
    } catch (problem) {
      error.textContent = problem.message
    }
  }

  const push = (body) => change('POST', `${path}/push`, body)

  const context = {
    number,
    newest,
    here,
    push,
    // Only the newest version can be changed.
    current: data.shown_version === newest,
  }
  const placed = data.discussions.filter((it) => it.version_id === data.shown_version)
  const others = data.discussions.filter((it) => !placed.includes(it))
  return [
    h('h2', {}, `!${data.iid} ${data.title}`),
    h('p', { class: 'muted' }, `${data.project} · ${data.state}${data.merged_by ? ` by ${data.merged_by}` : ''} · opened by ${data.author}`),
    data.description && h('p', { class: 'text' }, data.description),
    h(
      'div',
      { class: 'row' },
      h('span', {}, 'Version:'),
      ...data.all_versions.map((it) =>
        it.id === data.shown_version
          ? h('strong', { title: it.head }, `${number(it.id)}`)
          : h('a', { href: `${here}/${it.id}`, title: it.head }, `${number(it.id)}`),
      ),
      h('button', { type: 'button', onclick: () => push({}) }, 'Push a new version'),
      error,
    ),
    ...merging(data, (situation) => change('PUT', path, situation)),
    h('h2', {}, `Changes (${data.changes.length})`),
    ...(data.changes.length ? [] : [h('p', { class: 'muted' }, 'It has no changes.')]),
    ...data.changes.map((file) =>
      fileChanges(file, placed, `${here} ${file.new_path}`, data.changes.length, context),
    ),
    h('h2', {}, `Other discussions (${others.length})`),
    h('p', { class: 'muted' }, 'On the whole merge request, and on its other versions.'),
    ...others.map((it) => discussion(it, context)),
  ].filter(Boolean)
}

function fileChanges(file, discussions, key, count, context) {
  const own = discussions.filter((it) => positionOf(it).new_path === file.new_path)
  const tags = [
    file.added && 'added',
    file.deleted && 'deleted',
    file.old_path !== file.new_path && `renamed from ${file.old_path}`,
    file.generated && 'generated',
    file.left_out,
    own.length > 0 && `${own.length} ${own.length === 1 ? 'discussion' : 'discussions'}`,
  ].filter(Boolean)
  const element = h(
    'details',
    { class: 'file' },
    h('summary', {}, file.new_path, ' ', ...tags.flatMap((tag) => [h('span', { class: 'tag' }, tag), ' '])),
  )
  // Filled when it's opened: a large merge request has too many lines for all at once.
  const fill = () => {
    if (element.open && element.childElementCount === 1) element.append(...lines(file, own, context))
  }
  element.open = toggled.get(key) ?? count <= MANY_FILES
  fill()
  element.addEventListener('toggle', () => {
    toggled.set(key, element.open)
    fill()
  })
  return element
}

const positionOf = (it) => it.notes[0].position
const nameOf = (oldLine, newLine) => `${oldLine ?? ''}:${newLine ?? ''}`

function lines(file, discussions, context) {
  const onFile = discussions.filter((it) => positionOf(it).position_type === 'file')
  const rows = file.hunks.flatMap((hunk) => {
    const commented = new Set()
    const names = hunk.lines.map(([oldLine, newLine]) => nameOf(oldLine, newLine))
    for (const { old_line, new_line, line_range } of discussions.map(positionOf)) {
      const last = names.indexOf(nameOf(old_line, new_line))
      const start = line_range?.start
      const first = start ? names.indexOf(nameOf(start.old_line, start.new_line)) : last
      for (let at = first; at >= 0 && at <= last; at++) commented.add(at)
    }
    return [
      h('tr', { class: 'header' }, h('td', { colspan: 3 }, hunk.header)),
      ...hunk.lines.flatMap(([oldLine, newLine, text], at) => {
        const kind = oldLine === null ? 'added' : newLine === null ? 'removed' : ''
        const here = discussions.filter((it) => {
          const position = positionOf(it)
          return (
            position.position_type === 'text' &&
            nameOf(position.old_line, position.new_line) === names[at]
          )
        })
        const row = h(
          'tr',
          { class: `${kind} ${commented.has(at) ? 'commented' : ''}` },
          h('td', { class: 'number' }, `${oldLine ?? ''}`),
          h('td', { class: 'number' }, `${newLine ?? ''}`),
          h('td', {}, { added: '+', removed: '-' }[kind] ?? ' ', text),
        )
        const comments = here.map((it) => discussion(it, context))
        return comments.length
          ? [row, h('tr', {}, h('td', { class: 'comments', colspan: 3 }, ...comments))]
          : [row]
      }),
    ]
  })
  const why = {
    binary: 'A binary file.',
    too_large: 'The API leaves its diff out: too_large.',
    collapsed: 'The API leaves its diff out: collapsed.',
  }[file.left_out]
  return [
    why && h('p', { class: 'muted' }, why),
    !why && !rows.length && h('p', { class: 'muted' }, 'Its text is the same.'),
    ...onFile.map((it) => discussion(it, context)),
    rows.length > 0 && h('div', { class: 'scroll' }, h('table', { class: 'diff' }, h('tbody', {}, ...rows))),
  ].filter(Boolean)
}

function placeOf(position) {
  if (position.position_type === 'file') return 'the file'
  const name = (it) => (it.new_line === null ? `old line ${it.old_line}` : `line ${it.new_line}`)
  const range = position.line_range
  return range ? `${name(range.start)} to ${name(range.end)}` : name(position)
}

function discussion(it, { number, newest, here, push, current }) {
  const position = positionOf(it)
  const outdated = position && it.version_id !== newest
  const resolved = it.notes[0].resolved
  const change = () => {
    const { new_path: path, old_line, new_line } = position
    push({ change_lines: [new_line === null ? { path, old_line } : { path, new_line }] })
  }
  return h(
    'div',
    { class: `discussion ${resolved || !it.notes[0].resolvable ? 'done' : ''}` },
    position &&
      h(
        'div',
        { class: 'row muted' },
        h('span', {}, `${position.new_path}, ${placeOf(position)}`),
        outdated && h('a', { href: `${here}/${it.version_id}` }, `Outdated, on version ${number(it.version_id)}`),
        !outdated &&
          current &&
          position.position_type === 'text' &&
          h('button', { type: 'button', onclick: change }, 'Push a change to this line'),
      ),
    resolved && h('span', { class: 'tag' }, `Resolved by ${it.notes[0].resolved_by.username}`),
    ...it.notes.map((note) =>
      h(
        'div',
        { class: 'note' },
        h('span', { class: 'muted' }, `${note.author.username}, ${time(note.created_at)}`),
        note.system && h('span', { class: 'tag' }, 'system'),
        h('p', { class: 'text' }, note.body),
      ),
    ),
  )
}
