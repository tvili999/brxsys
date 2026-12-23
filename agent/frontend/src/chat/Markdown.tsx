import { MermaidBlock, fenceClosed, mermaidSource } from '@brxsys/ui-kit'
import { ImageOff } from '@brxsys/ui-kit/icons'
import { Children, createContext, useContext, useEffect, useMemo, useState, type ComponentProps, type ReactNode } from 'react'
import ReactMarkdown, { defaultUrlTransform, type Components, type Options, type UrlTransform } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { FileChip, MissingFileChip } from './FileChip'
import {
  fileBlob,
  fileGone,
  fileId,
  isImageType,
  linkedFileIds,
  loadedFile,
  markUndecodable,
  undecodable,
  type MarkdownNode,
} from './files'
import { PackageUiFrame } from './PackageUiFrame'
import { useFileMeta, useOpenFiles } from './preview'
import { UisContext, isUiLink, markAloneUis, uiId, withoutHalfReference } from './uis'

/**
 * An image from the system's file store, fetched with the user's token and shown from a blob URL.
 * Clicking it calls `onOpen` (the file viewer, which zooms). `size`, when known (a tool result's
 * image), shapes the loading box like the image, so it doesn't jump when the image comes. Only for
 * files known to be images: it fetches the whole file.
 */
export function FileImage({
  id,
  alt,
  size,
  onOpen,
}: {
  id: string
  alt: string
  size?: { width: number; height: number }
  onOpen: () => void
}) {
  // Keyed by id where it's used, so a changed src starts over rather than showing the old image.
  // A file fetched already shows at once, without a frame of the loading placeholder.
  // A file whose bytes didn't decode before shows as unavailable at once, not as a broken image.
  const [state, setState] = useState<{ url: string | null; failed: boolean }>(() =>
    undecodable(id) ? { url: null, failed: true } : { url: loadedFile(id)?.url ?? null, failed: false },
  )
  useEffect(() => {
    // Always awaited, even when the first render found nothing: another copy of the image may
    // have finished the fetch since then (the cached promise then resolves at once). A failure
    // already shown (bytes that aren't an image) stays.
    let live = true
    fileBlob(id).then(
      (file) => live && setState((prev) => (prev.failed || prev.url === file.url ? prev : { url: file.url, failed: false })),
      () => live && setState({ url: null, failed: true }),
    )
    return () => {
      live = false
    }
  }, [id])
  const { url, failed } = state
  if (failed) return <MissingImage alt={alt} />
  if (!url) return <LoadingImage alt={alt} size={size} />
  return (
    <button
      type="button"
      className="chat-image"
      aria-label={alt ? `Open image: ${alt}` : 'Open image'}
      onClick={(event) => {
        // An image inside a link opens here, not the link too.
        event.preventDefault()
        event.stopPropagation()
        onOpen()
      }}
    >
      {/* Bytes that aren't an image (e.g. a PDF) fail here, after the fetch worked. */}
      <img
        src={url}
        alt={alt}
        onError={() => {
          markUndecodable(id)
          setState({ url: null, failed: true })
        }}
      />
    </button>
  )
}

function MissingImage({ alt }: { alt: string }) {
  return (
    <span className="chat-image-missing" role="img" aria-label={alt ? `Image unavailable: ${alt}` : 'Image unavailable'}>
      <ImageOff aria-hidden />
      <span>
        Image unavailable
        {alt && <span className="chat-image-missing-alt">{alt}</span>}
      </span>
    </span>
  )
}

function LoadingImage({ alt, size }: { alt: string; size?: { width: number; height: number } }) {
  return (
    <span
      className="chat-image-loading"
      role="img"
      aria-label={alt ? `Loading image: ${alt}` : 'Loading image'}
      style={size && size.width > 0 && size.height > 0 ? { aspectRatio: `${size.width} / ${size.height}` } : undefined}
    />
  )
}

/** The file store files a Markdown text links or shows, in order: the viewer goes through them.
 * Filled from the parsed text by a remark plugin each time the text renders (so links that are
 * only text in code don't count), and read when a file is clicked. */
type Linked = { ids: string[] }
const LinkedFiles = createContext<Linked>({ ids: [] })

/** The remark plugin filling `into` with the file store files of the parsed text. */
function collectLinkedFiles(into: Linked) {
  return (tree: MarkdownNode) => {
    into.ids = linkedFileIds(tree)
  }
}

/** Opens the file `id` in the file viewer with the text's other files; `name` if its meta can't
 * be read. Files the store said are gone are left out. */
function useOpenLinked(id: string | null, name: string) {
  const linked = useContext(LinkedFiles)
  const open = useOpenFiles()
  return () => {
    if (id === null) return
    const ids = linked.ids.filter((file) => file === id || !fileGone(file))
    const at = ids.indexOf(id)
    // Not found (e.g. a URL the scan didn't take): alone.
    const files = (at === -1 ? [id] : ids).map((file) => ({ id: file, name: file === id ? name : undefined }))
    open(files, Math.max(at, 0))
  }
}

/**
 * A file store file shown as an image in a reply. Its meta is read first, so a file that isn't an
 * image (a video linked as one) shows as a chip and is never fetched whole.
 */
function StoreImage({ id, alt }: { id: string; alt: string }) {
  const meta = useFileMeta(id)
  const open = useOpenLinked(id, alt || (meta?.filename ?? ''))
  if (meta === undefined && !loadedFile(id) && !undecodable(id)) return <LoadingImage alt={alt} />
  if (meta === null && fileGone(id)) return <MissingImage alt={alt} />
  if (meta && !isImageType(meta.content_type)) {
    return (
      <FileChip
        id={id}
        name={alt || meta.filename}
        contentType={meta.content_type}
        size={meta.size}
        onOpen={open}
        inline
      />
    )
  }
  return <FileImage id={id} alt={alt} onOpen={open} />
}

/** An image: file store ones are fetched with the token; others as react-markdown shows them. */
function Image({ node: _node, src, alt, ...props }: ComponentProps<'img'> & { node?: unknown }) {
  const id = fileId(typeof src === 'string' ? src : null)
  if (id === null) return <img src={src} alt={alt} {...props} />
  return <StoreImage key={id} id={id} alt={alt ?? ''} />
}

/** The text of a link's children, when that's all they are. */
function plainText(children: ReactNode): string | null {
  let text = ''
  for (const child of Children.toArray(children)) {
    if (typeof child !== 'string' && typeof child !== 'number') return null
    text += String(child)
  }
  return text
}

/** A file store link: a chip with the file's kind, name and size, opening the file viewer. */
function StoreLink({ id, text }: { id: string; text: string }) {
  const meta = useFileMeta(id)
  const name = text.trim() || meta?.filename || 'file'
  const open = useOpenLinked(id, name)
  if (meta === null && fileGone(id)) return <MissingFileChip name={name} inline />
  return <FileChip id={id} name={name} contentType={meta?.content_type} size={meta?.size} onOpen={open} inline />
}

type LinkProps = ComponentProps<'a'> & {
  node?: { position?: { end: { offset?: number } } }
  /** Set by `markAloneUis`. */
  'data-alone'?: string
}

/** A link: one to a package's UI shows it, others go where they say. */
function Link({ 'data-alone': alone, node, ...props }: LinkProps) {
  const ui = uiId(props.href)
  if (ui === null) return isUiLink(props.href) ? <>{props.children}</> : <PlainLink {...props} />
  return (
    <UiLink id={ui} alone={alone !== undefined} end={node?.position?.end.offset ?? 0}>
      {props.children}
    </UiLink>
  )
}

/**
 * A link to a package's UI. Only the agent's own replies show it, and only one made in their session:
 * anywhere else it's its text. As a block when it's `alone` in its paragraph, else in the sentence, or
 * the way it can when it can't be shown so. `end` is where the link ends in the text.
 */
function UiLink({ id, alone, end, children }: { id: number; alone: boolean; end: number; children: ReactNode }) {
  const info = useContext(UisContext)
  const { text, writing, uis } = useContext(Source)
  const ui = uis ? info?.uis?.get(id) : undefined
  const missing = uis && !!info?.uis && !ui
  useEffect(() => {
    if (missing) info?.onMissing(id)
  }, [missing, info, id])
  // At the end of a reply that's still coming, a link alone so far may be the start of a sentence:
  // its page would have to load again.
  const undecided = writing && alone && end >= text.trimEnd().length
  // An autolink (`<brx-ui:1>`) has only the reference for a text: the UI's name says more.
  const bare = plainText(children) === `brx-ui:${id}`
  if (!ui) return bare && writing && uis ? null : <>{children}</>
  const label = bare ? ui.name : children
  if (undecided) return <>{label}</>
  const way = alone ? 'block' : 'inline'
  const display = ui.display.includes(way) ? way : ui.display[0]
  return <PackageUiFrame key={`${id}:${display}`} ui={ui} display={display} label={label} />
}

/** File store links open in the file viewer (the bare URL would be refused without the token);
 * others open next to the page, since it's in the shell's iframe. */
function PlainLink({ href, children, ...props }: ComponentProps<'a'>) {
  const id = fileId(href)
  const linkText = plainText(children)
  // An autolink (`<https://…/api/files/<id>>`) shows its URL: the chip shows the file's name instead.
  const text = linkText !== null && href !== undefined && linkText.trim() === href ? '' : linkText
  const open = useOpenLinked(id, text ?? '')
  if (id === null) {
    return (
      <a href={href} {...props} target="_blank" rel="noreferrer">
        {children}
      </a>
    )
  }
  if (text !== null) return <StoreLink key={id} id={id} text={text} />
  // Markup in it (e.g. an image): as a link, opening the viewer too.
  return (
    <a
      href={href}
      {...props}
      className="chat-file-link"
      onClick={(event) => {
        event.preventDefault()
        open()
      }}
    >
      {children}
    </a>
  )
}

/** The text being rendered, for the code blocks: whether a reply still being written has closed
 * a block's fence; and whether links to UIs show them (`uis`). In a context, so the components stay
 * the same and nothing remounts per word. */
const Source = createContext<{ text: string; writing: boolean; uis: boolean }>({ text: '', writing: false, uis: false })

/** A code block; a ```mermaid one is drawn as a diagram once it's complete. */
function Pre({ node, ...props }: ComponentProps<'pre'> & { node?: unknown }) {
  const { text, writing } = useContext(Source)
  const source = mermaidSource(node)
  if (source !== null) return <MermaidBlock source={source} complete={!writing || fenceClosed(text, node)} />
  return <pre {...props} className="bx-code-block" />
}

/** Links to UIs, besides what react-markdown lets through (it drops schemes it doesn't know). Wrong
 * ones too: `Link` shows their text, rather than a link to nowhere. */
const urlTransform: UrlTransform = (url, key) =>
  key === 'href' && isUiLink(url) ? url : defaultUrlTransform(url)

/** Raw HTML in the text isn't rendered (react-markdown's default), so a reply can't inject markup.
 * react-markdown's default `urlTransform` keeps `/api/files/<id>` and same-origin URLs as they are. */
const components: Components = {
  a: Link,
  img: Image,
  pre: Pre,
}

type MarkdownProps = { text: string; writing?: boolean; uis?: boolean }

/** A reply's text, as Markdown with GitHub's extensions (tables, task lists, strikethrough).
 * `writing`: the reply is still coming, so its last code block may be unfinished. `uis`: links to
 * packages' UIs show them; it's a reply of the agent's. */
export function Markdown({ text: source, writing = false, uis = false }: MarkdownProps) {
  const text = writing && uis ? withoutHalfReference(source) : source
  const linked = useMemo<Linked>(() => ({ ids: [] }), [])
  const remarkPlugins = useMemo<Options['remarkPlugins']>(() => [remarkGfm, [collectLinkedFiles, linked], markAloneUis], [linked])
  const context = useMemo(() => ({ text, writing, uis }), [text, writing, uis])
  return (
    <div className="chat-markdown">
      <Source.Provider value={context}>
        <LinkedFiles.Provider value={linked}>
          <ReactMarkdown remarkPlugins={remarkPlugins} components={components} urlTransform={urlTransform}>
            {text}
          </ReactMarkdown>
        </LinkedFiles.Provider>
      </Source.Provider>
    </div>
  )
}
