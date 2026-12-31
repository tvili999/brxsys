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
main { display: flow-root; padding: 4px; overflow-wrap: anywhere; }`

/** The document that runs a generated UI in the sandboxed frame. The policy comes first, so nothing is
 * outside it. */
export function frameDocument(ui: { html: string; input: unknown; styles: string; theme: string }): string {
  // Inside a script, so no text in the data may end it.
  const input = (JSON.stringify(ui.input) ?? 'null').replaceAll('<', '\\u003c')
  const head = `<!doctype html>
<html data-theme="${ui.theme === 'dark' ? 'dark' : 'light'}">
<head>
<meta http-equiv="Content-Security-Policy" content="${POLICY}">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<style>${ui.styles}${FRAME_STYLES}</style>
<script>window.ui = { input: ${input} }</script>
<script>${runtime}</script>
</head>
`
  const line = head.split('\n').length
  return `${head}<body><main data-line="${line}">${ui.html}</main></body>
</html>`
}
