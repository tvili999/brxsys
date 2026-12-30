const POLL_MILLISECONDS = 1000

const FAILURES = {
  no_answer: 'Never answer',
  late_answer: 'Answer 5 seconds late',
  server_error: 'Answer with a 500 error',
  invalid_grant: 'Refuse codes with invalid_grant',
  wrong_nonce: 'Wrong nonce',
  wrong_signature: 'Wrong signature',
  wrong_issuer: 'Wrong issuer',
  wrong_audience: 'Wrong audience',
  expired_token: 'Expired token',
  missing_groups: 'No groups in the token',
}

const SETTINGS = {
  issuer: 'Issuer',
  client_id: 'Client id',
  client_secret: 'Client secret',
  return_addresses: 'Return addresses',
}

const byId = (id) => document.getElementById(id)

function element(tag, properties, ...children) {
  const made = Object.assign(document.createElement(tag), properties)
  made.append(...children)
  return made
}

async function call(method, path) {
  const answer = await fetch(path, { method })
  if (!answer.ok) throw new Error(`The mock answered with ${answer.status}`)
  return answer
}

function fillTable(id, titles, rows) {
  const cells = (tag, values) => element('tr', {}, ...values.map((it) => element(tag, {}, it)))
  byId(id).replaceChildren(
    element('thead', {}, cells('th', titles)),
    element('tbody', {}, ...rows.map((row) => cells('td', row))),
  )
}

function showSettings(settings) {
  const entries = Object.entries(SETTINGS).flatMap(([name, label]) => [
    element('dt', {}, label),
    element('dd', {}, [settings[name]].flat().join(', ')),
  ])
  byId('settings').replaceChildren(...entries)
}

function showPeople(people) {
  fillTable(
    'people',
    ['Username', 'Name', 'Email', 'Groups'],
    people.map((it) => [it.username, it.name, it.email, it.groups.join(', ')]),
  )
}

function showSwitches(failures) {
  const switches = failures.map(({ name }) => {
    const box = element('input', { type: 'checkbox', id: name })
    box.addEventListener('change', () =>
      act(box.checked ? 'PUT' : 'DELETE', `mock/failures/${name}`),
    )
    return element('label', {}, box, FAILURES[name] ?? name)
  })
  byId('failures').replaceChildren(...switches)
}

function showRequests(requests) {
  const rows = requests.map((it) => {
    const sent = element('div', {}, element('code', {}, `${it.method} ${it.address}`))
    if (it.body) sent.append(element('code', { className: 'muted' }, it.body))
    const answer = element('div', {}, String(it.status ?? 'Not answered'))
    if (it.problem) answer.append(element('code', { className: 'bad' }, it.problem))
    return [new Date(it.at_milliseconds).toLocaleTimeString(), it.client ?? '', sent, answer]
  })
  fillTable('requests', ['Time', 'Client', 'Request', 'Answer'], rows)
}

let shownRequests

function update({ failures, requests }) {
  for (const { name, on } of failures) byId(name).checked = on
  const newRequests = JSON.stringify(requests)
  if (newRequests !== shownRequests) showRequests(requests)
  shownRequests = newRequests
}

function showProblem(message) {
  byId('problem').textContent = message
  byId('problem').hidden = !message
}

let actions = 0

async function refresh() {
  const actionsBefore = actions
  try {
    const state = await (await call('GET', 'mock/state')).json()
    if (actions !== actionsBefore) return
    if (!byId('failures').hasChildNodes()) {
      showSettings(state.settings)
      showPeople(state.people)
      showSwitches(state.failures)
    }
    update(state)
    showProblem('')
  } catch (error) {
    showProblem(`${error.message}. Is the mock still running?`)
  }
}

async function act(method, path) {
  actions += 1
  try {
    await call(method, path)
  } catch {
    showProblem('The mock could not be reached.')
  }
  actions += 1
  await refresh()
}

async function poll() {
  await refresh()
  setTimeout(poll, POLL_MILLISECONDS)
}

byId('reset').addEventListener('click', () => act('POST', 'mock/reset'))
poll()
