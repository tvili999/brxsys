// What the two pages share: the look the user chose, and calls to the package as that user, with the
// token handshake of @brxsys/client done by hand to need no build.

const chosen = localStorage.getItem('brxsys.theme')
const dark = chosen ? chosen === 'dark' : matchMedia('(prefers-color-scheme: dark)').matches
document.documentElement.dataset.theme = dark ? 'dark' : 'light'

const token = () =>
  new Promise((resolve, reject) => {
    if (window.parent === window) return reject(new Error('Open this page in brxsys.'))
    const { port1, port2 } = new MessageChannel()
    port1.onmessage = ({ data }) => (data.grant ? resolve(data.grant.token) : reject(new Error(data.error)))
    const request = { type: 'brxsys:token-request', id: String(Math.random()) }
    window.parent.postMessage(request, location.origin, [port2])
  })

export async function call(method, path) {
  const response = await fetch(path, { method, headers: { Authorization: `Bearer ${await token()}` } })
  if (response.status === 204) return null
  const answer = await response.json().catch(() => ({}))
  if (!response.ok) throw new Error(answer.error ?? `The package answered ${response.status}.`)
  return answer
}
