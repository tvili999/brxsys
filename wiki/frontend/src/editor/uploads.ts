import { Fragment, type Node } from 'prosemirror-model'
import { Plugin, PluginKey } from 'prosemirror-state'
import { Decoration, DecorationSet, type EditorView } from 'prosemirror-view'
import { formatBytes } from '@brxsys/ui-kit'
import { upload } from '../api'
import { fileHref } from '../links'
import { writeFragment } from './markdown'
import { schema } from './schema'

type Change = { add: { id: object; pos: number; dom: HTMLElement } } | { remove: object }

const key = new PluginKey<DecorationSet>('uploads')

/** What's being uploaded, shown where it'll be, which moves with the text around it. */
export const uploads = new Plugin<DecorationSet>({
  key,
  state: {
    init: () => DecorationSet.empty,
    apply(tr, before) {
      const set = before.map(tr.mapping, tr.doc)
      const change = tr.getMeta(key) as Change | undefined
      if (!change) return set
      if ('remove' in change) return set.remove(set.find(undefined, undefined, (spec) => spec.id === change.remove))
      const { id, pos, dom } = change.add
      return set.add(tr.doc, [Decoration.widget(pos, dom, { id, side: 1, ignoreSelection: true })])
    },
  },
  props: { decorations: (state) => key.getState(state) },
})

function progressOf(file: File) {
  const dom = document.createElement('span')
  dom.className = 'wk-upload'
  dom.contentEditable = 'false'
  dom.setAttribute('role', 'status')
  const label = document.createElement('span')
  label.textContent = `Uploading ${file.name || 'a pasted image'} · ${formatBytes(file.size)}`
  const progress = document.createElement('progress')
  progress.value = 0
  progress.setAttribute('aria-label', `Upload of ${file.name || 'a pasted image'}`)
  dom.append(label, progress)
  return { dom, progress }
}

/** Puts a file's image or link at a place, in a paragraph of its own where there's no text. */
function put(view: EditorView, pos: number, node: Node) {
  const $pos = view.state.doc.resolve(pos)
  const { tr } = view.state
  if ($pos.parent.type.spec.code) tr.insert($pos.after(), schema.nodes.paragraph.create(null, node))
  else if (!$pos.parent.inlineContent) tr.insert(pos, schema.nodes.paragraph.create(null, node))
  else {
    const before = $pos.nodeBefore
    const apart = before && !(before.isText && /\s$/.test(before.text!)) ? [schema.text(' '), node] : [node]
    tr.insert(pos, apart)
  }
  view.dispatch(tr)
}

type Options = {
  onError: (message: string) => void
  /** The page was left meanwhile: the Markdown to add to it. */
  onLate: (markdown: string) => void
}

/** Uploads files, and puts each where it was dropped or pasted: images inline, others as links. */
export function uploadFiles(view: EditorView, files: File[], at: number, { onError, onLate }: Options) {
  for (const file of files) {
    const id = {}
    const { dom, progress } = progressOf(file)
    view.dispatch(view.state.tr.setMeta(key, { add: { id, pos: at, dom } } satisfies Change))
    const place = () => key.getState(view.state)?.find(undefined, undefined, (spec) => spec.id === id)[0]?.from
    const finish = () => {
      if (!view.isDestroyed) view.dispatch(view.state.tr.setMeta(key, { remove: id } satisfies Change))
    }
    upload(file, (done) => (progress.value = done)).then(
      ({ id: stored, filename }) => {
        const href = fileHref(stored)
        const node = file.type.startsWith('image/')
          ? schema.nodes.image.create({ src: href, alt: filename })
          : schema.text(filename, [schema.marks.link.create({ href })])
        if (view.isDestroyed) return onLate(writeFragment(Fragment.from(schema.nodes.paragraph.create(null, node))))
        // Where it was is gone when the text around it was deleted: then it goes to the end.
        const pos = place() ?? view.state.doc.content.size
        finish()
        put(view, pos, node)
      },
      (err: unknown) => {
        finish()
        const name = file.name ? `“${file.name}”` : 'the pasted image'
        onError(`Couldn't upload ${name}: ${err instanceof Error ? err.message : String(err)}`)
      },
    )
  }
}
