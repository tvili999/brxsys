/** Makes an element. Texts are only ever put in as texts, never as HTML. */
export function h(tag, properties = {}, ...children) {
  const element = document.createElement(tag)
  for (const [name, value] of Object.entries(properties)) {
    if (name.startsWith('on')) element.addEventListener(name.slice(2), value)
    else if (value === true) element.setAttribute(name, '')
    else if (value !== false && value != null) element.setAttribute(name, value)
  }
  element.append(...children.flat().filter((child) => child != null && child !== false && child !== ''))
  return element
}

/** Calls the mock, and throws an error that can be shown. */
export async function send(method, path, body) {
  let answer
  try {
    answer = await fetch(path, {
      method,
      headers: body ? { 'Content-Type': 'application/json' } : {},
      body: body && JSON.stringify(body),
    })
  } catch {
    throw new Error("The mock doesn't answer. Is it still running?")
  }
  const text = await answer.text()
  if (!answer.ok) {
    let message = text
    try {
      const { error, message: said } = JSON.parse(text)
      message = error ?? said
    } catch {
      // Not JSON: the text itself says it.
    }
    throw new Error(message || `The mock answered with ${answer.status}`)
  }
  return text ? JSON.parse(text) : null
}

export function table(head, rows) {
  return h(
    'div',
    { class: 'scroll' },
    h(
      'table',
      {},
      h('thead', {}, h('tr', {}, ...head.map((cell) => h('th', {}, cell)))),
      h('tbody', {}, ...rows.map((row) => h('tr', {}, ...row.map((cell) => h('td', {}, cell))))),
    ),
  )
}

export function time(at) {
  return new Date(at).toLocaleString()
}
