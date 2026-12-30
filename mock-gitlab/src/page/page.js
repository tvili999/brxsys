// The mock's page. It reads the state again and again, so what a client does shows by itself.

import { h, send, table } from './dom.js'
import { failures } from './failures.js'
import { mergeRequest } from './merge-request.js'
import { requests } from './requests.js'

const POLL = 1500

/** Each view gives its elements, and is made again when something changed in the mock. */
const views = {
  '': mergeRequests,
  users,
  mr: mergeRequest,
  requests,
  failures,
}

const main = document.querySelector('main')
const failing = document.getElementById('failing')
const problem = document.getElementById('problem')

/** What's shown now: the address, and what says that the data changed. */
let shown = ''

function mergeRequests(state) {
  return state.projects.flatMap((project) => [
    h('h2', {}, project.path),
    h(
      'p',
      { class: 'muted' },
      project.public ? 'Everyone sees it' : `Only ${project.members.join(' and ')} can see it`,
    ),
    project.merge_requests.length
      ? mergeRequestTable(project)
      : h('p', { class: 'muted' }, 'It has no merge requests.'),
  ])
}

function mergeRequestTable(project) {
  return table(
    ['', 'Title', 'By', 'State', 'Merging', 'Files', 'Versions', 'Threads'],
    project.merge_requests.map((it) => [
      `!${it.iid}`,
      h('a', { href: `#/mr/${encodeURIComponent(project.path)}/${it.iid}` }, it.title),
      it.author,
      it.state,
      it.merge_status,
      it.files,
      it.versions,
      it.threads ? `${it.threads} (${it.open_threads} open)` : '',
    ]),
  )
}

function users(state) {
  const rows = state.users.flatMap((user) =>
    user.tokens.map((token) => [
      user.username,
      h('code', {}, token.value),
      token.scopes.join(', '),
      token.state === 'active' ? 'Active' : h('span', { class: 'bad' }, token.state),
      token.expires_at,
    ]),
  )
  return [
    h('h2', {}, 'Users and tokens'),
    h('p', { class: 'muted' }, `The API is at ${state.url}/api/v4`),
    table(['User', 'Token', 'Scope', 'State', 'Expires'], rows),
  ]
}

async function refresh() {
  const address = location.hash
  try {
    const state = await send('GET', 'mock/state')
    const [view, ...rest] = address.replace(/^#?\/?/, '').split('/').map(decodeURIComponent)
    failing.textContent = state.failing ? ` (${state.failing} on)` : ''
    const live = view === 'requests' || view === 'failures'
    const now = `${address} ${state.revision} ${live ? `${state.failing} ${state.requests}` : ''}`
    if (now !== shown) {
      const content = await (views[view] ?? mergeRequests)(state, rest, refresh)
      // Someone went on meanwhile, and that has its own refresh.
      if (address !== location.hash) return
      const focused = document.activeElement
      main.replaceChildren(...content)
      // The form for failures stays the same, but loses the focus when it's put in again.
      if (focused.isConnected) focused.focus()
      shown = now
      for (const link of document.querySelectorAll('nav a')) {
        const current = link.getAttribute('href') === `#/${view === 'mr' ? '' : view}`
        if (current) link.setAttribute('aria-current', 'page')
        else link.removeAttribute('aria-current')
      }
    }
    problem.hidden = true
  } catch (error) {
    problem.textContent = error.message
    problem.hidden = false
  }
}

document.getElementById('reset').addEventListener('click', async () => {
  await send('POST', 'mock/reset').catch(() => {})
  refresh()
})
addEventListener('hashchange', refresh)

async function poll() {
  await refresh()
  setTimeout(poll, POLL)
}
poll()
