export type Message = { title: string | null; body: string }

export function splitMessage(message: string): Message {
  const [title, ...rest] = message.replace(/\r\n?/g, '\n').trim().split('\n')
  return { title: title.trim() || null, body: rest.join('\n').replace(/^(?:[ \t]*\n)+/, '').trimEnd() }
}

const TRAILER = /^(?:[a-z\d]+(?:-[a-z\d]+)*: \S|\(cherry picked from commit )/i
const SIGNED_BY_SOMEONE = /^[a-z]+(?:-[a-z]+)*-by: \S/i
const CONTINUED = /^\s+\S/
const LINE_BREAK = '  '
const BLANK_LINES = /(\n(?:[ \t]*\n)+)/

export function asMarkdown(body: string): string {
  return body.split(BLANK_LINES).map(breakTrailers).join('')
}

function breakTrailers(paragraph: string): string {
  const lines = paragraph.split('\n')
  const onlyTrailers = TRAILER.test(lines[0]) && lines.every((line) => TRAILER.test(line) || CONTINUED.test(line))
  const startsLine = (line: string) => (onlyTrailers ? TRAILER : SIGNED_BY_SOMEONE).test(line)
  return lines.map((line, at) => (at + 1 < lines.length && startsLine(lines[at + 1]) ? line.trimEnd() + LINE_BREAK : line)).join('\n')
}
