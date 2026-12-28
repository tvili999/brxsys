// The mock's page. It reads the state again and again, so what a client does shows by itself.

import { h, send, table } from './dom.js'
import { mergeRequest } from './merge-request.js'

const POLL = 1500

/** Each view gives its elements, and is made again when something changed in the mock. */
const views = {
  '': mergeRequests,
  users,
  mr: mergeRequest,
}

const main = document.querySelector('main')
const problem = document.getElementById('problem')

/** What's shown now: the address, and the revision of the data. */
let shown = ''

function mergeRequests(state) {
  return state.projects.flatMap((project) => [
    h('h2', {}, project.path),
    h(
      'p',
      { class: 'muted' },
      project.public ? 'Everyone sees it' : `Only ${project.members.join(' and ')} can see it`,
    ),
    table(
      ['', 'Title', 'By', 'State', 'Files', 'Versions', 'Threads'],
      project.merge_requests.map((it) => [
        `!${it.iid}`,
        h('a', { href: `#/mr/${encodeURIComponent(project.path)}/${it.iid}` }, it.title),
        it.author,
        it.state,
        it.files,
        it.versions,
        it.threads ? `${it.threads} (${it.open_threads} open)` : '',
      ]),
    ),
  ])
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
    const now = `${address} ${state.revision}`
    if (now !== shown) {
      const content = await (views[view] ?? mergeRequests)(state, rest, refresh)
      // Someone went on meanwhile, and that has its own refresh.
      if (address !== location.hash) return
      main.replaceChildren(...content)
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
