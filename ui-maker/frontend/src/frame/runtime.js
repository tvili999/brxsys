// Runs in the sandboxed frame before the generated code (see `document.ts`): `window.ui` has the data
// already. It tells the page around it when the UI started, how high it is and what failed.
{
  const send = (message) => parent.postMessage(message, '*')
  const fail = (error) => send({ type: 'error', error: String(error) })

  addEventListener('error', (event) => {
    // The browser's way to say that sizes changed once more while it handled them.
    if (event.message.startsWith('ResizeObserver loop')) return
    // The line in the generated code, which the model knows, not in the whole document.
    const line = event.lineno - Number(document.querySelector('main')?.dataset.line) + 1
    fail(line > 0 ? `${event.message} (line ${line})` : event.message)
  })
  addEventListener('unhandledrejection', (event) => fail(event.reason))
  addEventListener('message', (event) => {
    if (event.source === parent && event.data?.type === 'theme') {
      document.documentElement.dataset.theme = event.data.theme
    }
  })
  // The CSP doesn't cover WebRTC, which could reach the network.
  for (const name of ['RTCPeerConnection', 'webkitRTCPeerConnection', 'RTCDataChannel']) delete window[name]
  Object.freeze(window.ui)

  addEventListener('DOMContentLoaded', () => {
    const main = document.querySelector('main')
    const height = () => main.getBoundingClientRect().height
    const isEmpty = () => height() < 1 || (!main.innerText.trim() && !main.querySelector('svg, canvas, img, input'))
    // A UI may draw itself a moment later.
    const start = (tries) => {
      if (isEmpty() && tries > 0) return setTimeout(start, 250, tries - 1)
      send({ type: 'started', empty: isEmpty(), height: height() })
      new ResizeObserver(() => send({ type: 'size', height: height() })).observe(main)
    }
    start(6)
  })
}
