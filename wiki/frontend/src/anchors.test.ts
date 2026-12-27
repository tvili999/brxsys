import { expect, it } from 'vitest'
import { anchorsOf, findAnchor } from './anchors'
import { Source } from './editor/markdown'

/** The same as in `backend/src/search/split.rs`. */
const PAGE = `# When labels *change*
# Árvíztűrő \`tükör_fúró\`!
# Setup
# Setup
# Setup 2
# ???
# a - b
# ![logo](x.png) Shop & [co](https://a.example)
# <b>Bold</b>`
const ANCHORS = ['when-labels-change', 'árvíztűrő-tükör_fúró', 'setup', 'setup-2', 'setup-2-2', 'section', 'a---b', 'shop-co', 'bboldb']

it('names headings as search links to them', () => {
  const { doc } = new Source(PAGE)
  const headings: { pos: number; text: string }[] = []
  doc.descendants((node, pos) => void (node.type.name === 'heading' && headings.push({ pos, text: node.textContent })))
  expect(anchorsOf(headings.map((heading) => heading.text))).toEqual(ANCHORS)
  expect(ANCHORS.map((anchor) => findAnchor(doc, anchor))).toEqual(headings.map((heading) => heading.pos))
  expect(findAnchor(doc, 'gone')).toBeNull()
})
