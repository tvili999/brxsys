import type { Node } from 'prosemirror-model'

/**
 * A page's headings by their names in its link (`#/page/<id>?at=<name>`): the heading in lowercase, with a `-`
 * for the spaces and without punctuation, and numbered when there's another one alike. Search makes
 * its links by the same rules (`backend/src/search/split.rs`): keep them alike.
 */
export function anchorsOf(headings: string[]): string[] {
  const taken = new Set<string>()
  return headings.map((heading) => {
    const words = heading.toLowerCase().replace(/[^\p{Alphabetic}\p{N}\s_-]/gu, '')
    const name = words.trim().split(/\s+/).join('-') || 'section'
    let anchor = name
    for (let number = 2; taken.has(anchor); number++) anchor = `${name}-${number}`
    taken.add(anchor)
    return anchor
  })
}

/** Where the heading with this name is in the page. */
export function findAnchor(doc: Node, anchor: string): number | null {
  const headings: { pos: number; text: string }[] = []
  doc.descendants((node, pos) => {
    if (node.type.name === 'heading') headings.push({ pos, text: node.textContent })
  })
  const at = anchorsOf(headings.map((heading) => heading.text)).indexOf(anchor)
  return at === -1 ? null : headings[at].pos
}
