// The requests that arrived.

import { h, send, table, time } from './dom.js'

/** The requests whose details are open, so that they stay open when the list is drawn again. */
const open = new Set()

export async function requests(_, __, refresh) {
  const { requests } = await send('GET', 'mock/requests')
  const clear = async () => {
    await send('DELETE', 'mock/requests').catch(() => {})
    refresh()
  }
  return [
    h('h2', {}, 'Requests'),
    h(
      'div',
      { class: 'row' },
      h('span', { class: 'muted' }, 'The newest 500 to the API, the last one first.'),
      requests.length > 0 && h('button', { type: 'button', onclick: clear }, 'Clear'),
    ),
    requests.length > 0
      ? table(['Time', 'User', 'Request', 'Answer'], requests.map(row))
      : h('p', {}, 'None arrived yet.'),
  ]
}

function row(it) {
  const failed = it.gave_up || it.status >= 400
  const user = it.user
    ? [it.user, ' ', h('span', { class: 'muted' }, `(${it.token})`)]
    : [h('span', { class: 'muted' }, it.token ? 'unknown token' : 'no token')]
  const status = it.gave_up ? 'none, the client gave up' : (it.status ?? 'waiting')
  const took = it.milliseconds === null ? '' : ` in ${it.milliseconds} ms`
  return [
    time(it.at),
    h('span', {}, ...user),
    details(it),
    h('span', { class: failed ? 'bad' : '' }, `${status}${took}`),
  ]
}

/** The request, which opens when it has more to show. */
function details(it) {
  const name = h('code', {}, `${it.method} ${it.path}`)
  if (!it.body && !it.error) return name
  const element = h(
    'details',
    {},
    h('summary', {}, name),
    it.body && h('pre', {}, it.body),
    it.error && h('pre', { class: 'bad' }, it.error),
  )
  element.open = open.has(it.id)
  element.addEventListener('toggle', () => {
    if (element.open) open.add(it.id)
    else open.delete(it.id)
  })
  return element
}
