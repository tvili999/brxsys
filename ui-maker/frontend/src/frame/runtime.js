// Runs in the sandboxed frame before the generated code (see `document.ts`): `window.ui` has the data
// already, and `window.ask` what the user is asked for, if anything. It tells the page around it when the UI
// started, how high it is, what failed and what the user answers.
{
  const { ask } = window
  delete window.ask
  const isAnswered = ask !== undefined && 'answer' in ask
  /** Whether the generated code looked at the answer. If not, it can't have drawn it. */
  let readAnswer = false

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

  // The generated code isn't trusted to say that the user answered. Everything that decides on it is taken
  // here, before that code runs and could replace it, and the answer goes through a port it can't get at.
  const answering = () => {
    // The frame's own: a click in the chat around it doesn't count, whatever has the focus.
    const isActive = Object.getOwnPropertyDescriptor(UserActivation.prototype, 'isActive').get.bind(
      navigator.userActivation,
    )
    // Code can take the focus while the user types elsewhere, and get their keys. So an answer only counts once
    // the user was seen coming in, with the pointer or Tab. That Tab may have been before the frame, which the
    // page knows. Keys in a frame that the code makes in this one aren't heard here, so they never count.
    const { apply } = Reflect
    const keyOf = Object.getOwnPropertyDescriptor(KeyboardEvent.prototype, 'key').get
    let cameIn = false
    let usesKeys = false
    const hear = (type, listener) => addEventListener(type, (event) => event.isTrusted && listener(event), true)
    hear('pointerdown', () => (cameIn = true))
    hear('keydown', (event) => {
      usesKeys = true
      if (apply(keyOf, event, []) === 'Tab') cameIn = true
    })
    // A click that no key made: a screen reader's comes without a pointer.
    hear('click', () => {
      if (!usesKeys) cameIn = true
    })
    hear('blur', (event) => {
      if (event.target === window) cameIn = usesKeys = false
    })

    const { port1, port2 } = new MessageChannel()
    const answer = port1.postMessage.bind(port1)
    parent.postMessage({ type: 'answers' }, '*', [port2])

    let clicked = null
    let isWaiting = false
    const note = document.createElement('p')
    note.className = 'bx-small'
    note.setAttribute('role', 'alert')
    note.style.cssText = 'margin: 8px 0 0; color: var(--bx-rose)'
    // A moment later, when the generated code is done with the click and drew what it wanted to.
    const refuse = (why) =>
      setTimeout(() => {
        note.textContent = why
        if (clicked?.isConnected) (clicked.closest('.bx-row') ?? clicked).after(note)
        else document.querySelector('main').append(note)
      })
    addEventListener('click', (event) => (clicked = event.target.closest?.('button') ?? null), true)
    port1.onmessage = (event) => {
      isWaiting = false
      refuse(event.data.refused)
    }
    return (value) => {
      if (isWaiting) return
      note.remove()
      let json
      try {
        json = JSON.parse(JSON.stringify(value))
      } catch {
        return refuse('The answer can’t be sent')
      }
      const wrong = misfit(ask.output, json)
      if (wrong) return refuse(wrong)
      if (!isActive()) return refuse('Only you can answer: click the button')
      isWaiting = true
      answer({ value: json, cameIn })
    }
  }

  // An answered UI is only there to be read. The generated code doesn't hear of clicks and keys any more, and
  // what the browser itself would change is disabled.
  const lock = () => {
    const heard = 'click dblclick pointerdown mousedown touchstart keydown keypress keyup input change paste submit'
    for (const type of heard.split(' ')) addEventListener(type, (event) => event.stopImmediatePropagation(), true)
    for (const type of ['beforeinput', 'dragstart', 'drop']) {
      addEventListener(
        type,
        (event) => {
          event.preventDefault()
          event.stopImmediatePropagation()
        },
        true,
      )
    }
    const disable = () => {
      for (const control of document.querySelectorAll('button, input, select, textarea')) {
        if (!control.disabled) control.disabled = true
      }
    }
    new MutationObserver(disable).observe(document, { childList: true, subtree: true, attributeFilter: ['disabled'] })
  }

  if (ask) {
    Object.defineProperty(window.ui, 'answer', {
      get() {
        readAnswer = true
        return ask.answer
      },
    })
    window.ui.submit = isAnswered ? () => {} : answering()
    if (isAnswered) lock()
  }
  Object.freeze(window.ui)

  addEventListener('DOMContentLoaded', () => {
    const main = document.querySelector('main')
    const height = () => main.getBoundingClientRect().height
    const isEmpty = () => height() < 1 || (!main.innerText.trim() && !main.querySelector('svg, canvas, img, input'))
    // A UI may draw itself a moment later.
    const start = (tries) => {
      if (isEmpty() && tries > 0) return setTimeout(start, 250, tries - 1)
      send({ type: 'started', empty: isEmpty(), ignored: isAnswered && !readAnswer, height: height() })
      new ResizeObserver(() => send({ type: 'size', height: height() })).observe(main)
    }
    start(6)
  })
}
