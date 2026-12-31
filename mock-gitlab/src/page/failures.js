// Switching failures on and off.

import { h, send, table } from './dom.js'

const KINDS = {
  error: 'Answer with an error',
  no_answer: 'Never answer',
  delay: 'Answer late',
  rate_limit: 'Limit the requests',
}

/** The fields only some kinds have, with what they start with. */
const FIELDS = [
  { name: 'status', label: 'Status', kinds: ['error'], value: 500, min: 400, max: 599 },
  { name: 'limit', label: 'Requests', kinds: ['rate_limit'], value: 0, min: 0 },
  { name: 'seconds', label: 'Seconds', kinds: ['delay', 'rate_limit'], value: 5, min: 1, max: 600 },
]

/** What narrows a failure. Left empty, it's for every request. */
const NARROW = [
  { name: 'method', label: 'Only this method', placeholder: 'POST' },
  { name: 'path', label: 'Only paths with', placeholder: '/discussions' },
  { name: 'user', label: 'Only this user', placeholder: 'anna' },
  { name: 'times', label: 'Only so many times', type: 'number', min: 1 },
]

function describe(failure) {
  const { kind, status, seconds, limit } = failure
  if (kind === 'error') return `Answer with ${status}`
  if (kind === 'delay') return `Answer ${seconds} seconds late`
  if (kind === 'rate_limit') return `Allow ${limit} requests in ${seconds} seconds`
  return KINDS[kind]
}

/** Kept while the list is drawn again, so that nothing typed is lost. */
let form

function makeForm() {
  const input = (field) => h('input', { type: 'number', ...field, label: null, kinds: null, required: true })
  const kind = h(
    'select',
    { name: 'kind' },
    ...Object.entries(KINDS).map(([value, label]) => h('option', { value }, label)),
  )
  const fields = FIELDS.map((field) => ({ ...field, element: h('label', {}, field.label, input(field)) }))
  const error = h('p', { class: 'bad', role: 'alert' })
  // A field that's hidden is also disabled, so that it isn't sent.
  const show = () => {
    for (const { kinds, element } of fields) {
      element.hidden = !kinds.includes(kind.value)
      element.lastChild.disabled = element.hidden
    }
  }
  kind.addEventListener('change', show)
  show()

  const submit = async (event, refresh) => {
    event.preventDefault()
    const failure = {}
    for (const [name, value] of new FormData(event.target)) {
      const isNumber = event.target.elements[name].type === 'number'
      if (value !== '') failure[name] = isNumber ? Number(value) : value
    }
    try {
      await send('POST', 'mock/failures', failure)
      error.textContent = ''
      refresh()
    } catch (problem) {
      error.textContent = problem.message
    }
  }
  return (refresh) =>
    h(
      'form',
      { class: 'fields', onsubmit: (event) => submit(event, refresh) },
      h('label', {}, 'Failure', kind),
      ...fields.map((field) => field.element),
      ...NARROW.map(({ label, ...field }) => h('label', {}, label, h('input', field))),
      h('button', {}, 'Switch on'),
      error,
    )
}

export async function failures(_, __, refresh) {
  const { failures } = await send('GET', 'mock/failures')
  form ??= makeForm()(refresh)
  const off = async (path) => {
    // It may have switched itself off meanwhile, which is as good.
    await send('DELETE', path).catch(() => {})
    refresh()
  }
  const narrowed = (it) =>
    [it.method, it.path, it.user && `from ${it.user}`].filter(Boolean).join(' ') || 'Every request'
  return [
    h('h2', {}, 'Failures'),
    h('p', { class: 'muted' }, 'Requests to the API fail like this until it is switched off.'),
    form,
    failures.length > 0
      ? table(
          ['Failure', 'For', 'Times left', ''],
          failures.map((it) => [
            describe(it),
            narrowed(it),
            it.times ?? 'No limit',
            h('button', { type: 'button', onclick: () => off(`mock/failures/${it.id}`) }, 'Switch off'),
          ]),
        )
      : h('p', {}, 'None is on.'),
    failures.length > 1 &&
      h('button', { type: 'button', onclick: () => off('mock/failures') }, 'Switch all off'),
  ].filter(Boolean)
}
