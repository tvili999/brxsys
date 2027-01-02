import type { Schema } from './misfit.js'
import misfit from './misfit.js?raw'
import runtime from './runtime.js?raw'

/** What the frame with a generated UI may do: run scripts, and nothing else. */
export const SANDBOX = 'allow-scripts'

/** Only what's in the document itself: no network, no other files, no forms. */
const POLICY = [
  "default-src 'none'",
  "script-src 'unsafe-inline'",
  "style-src 'unsafe-inline'",
  'img-src data:',
  'font-src data:',
  "form-action 'none'",
  "base-uri 'none'",
].join('; ')

const FRAME_STYLES = `
html, body { background: transparent; overflow-x: hidden; }
[hidden] { display: none !important; }
main { display: flow-root; padding: 4px; overflow-wrap: anywhere; }`

/** An answered UI is there to be read: the choices in it aren't dimmed, although they're disabled. A button
 * that's left in it is no choice. */
const ANSWERED_STYLES = `
main :disabled:not(.bx-button, .bx-icon-button), main [class*='--disabled'] { opacity: 1 !important; cursor: default !important; }
main .bx-chip[aria-pressed='true']:disabled { color: var(--bx-accent-text); }`

/** What the user is asked for, and what they answered if they did. */
export type Ask = { output: Schema; answer?: unknown }

type Content = { html: string; input: unknown; ask?: Ask; styles: string; theme: string }

/** A value for a script in the document, so no text in it may end that. */
const literal = (value: unknown) => (JSON.stringify(value) ?? 'null').replaceAll('<', '\\u003c')

/** The document that runs a generated UI in the sandboxed frame. The policy comes first, so nothing is
 * outside it. */
export function frameDocument(ui: Content): string {
  const isAnswered = ui.ask !== undefined && 'answer' in ui.ask
  const head = `<!doctype html>
<html data-theme="${ui.theme === 'dark' ? 'dark' : 'light'}">
<head>
<meta http-equiv="Content-Security-Policy" content="${POLICY}">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<style>${ui.styles}${FRAME_STYLES}${isAnswered ? ANSWERED_STYLES : ''}</style>
<script>window.ui = { input: ${literal(ui.input)} }</script>${ui.ask ? `\n<script>window.ask = ${literal(ui.ask)}</script>` : ''}
<script>(() => {
${misfit.replace('export function', 'function')}
${runtime}
})()</script>
</head>
`
  const line = head.split('\n').length
  return `${head}<body><main data-line="${line}">${ui.html}</main></body>
</html>`
}
