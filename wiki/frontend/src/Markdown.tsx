import { MermaidBlock, mermaidSource } from '@brxsys/ui-kit'
import { FileText, Paperclip } from '@brxsys/ui-kit/icons'
import { memo, useContext, useEffect, useState, type ComponentProps } from 'react'
import ReactMarkdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { fileBlob } from './api'
import { linkedFile, linkedPage, pageUrl } from './links'
import { openFile } from './preview'
import { Wiki } from './wiki'

/**
 * A stored image; a click opens it in the file viewer. Files need the user's token, which an <img>
 * can't send, so it's fetched and shown from a blob URL.
 */
function Image({ src, alt }: { src?: string; alt?: string }) {
  const id = linkedFile(src)
  const [image, setImage] = useState<{ url: string; type: string } | null>(null)
  const [failed, setFailed] = useState(false)
  useEffect(() => {
    if (id === null) return
    let live = true
    fileBlob(id).then(
      (blob) => live && setImage(blob),
      () => live && setFailed(true),
    )
    return () => {
      live = false
    }
  }, [id])
  // Only the wiki's own files: other images would load from anywhere, and tell whoever serves them
  // that someone read the page.
  if (id === null) return <span className="wk-missing">{alt || 'image'}</span>
  if (failed) return <span className="wk-missing">{alt || 'image'} (couldn't load)</span>
  if (!image) return <span className="wk-loading" aria-label="Loading image" />
  return (
    <button type="button" className="wk-image" title={`Open ${alt || 'image'}`} onClick={() => openFile(id, alt ?? '', image.type)}>
      <img src={image.url} alt={alt ?? ''} />
    </button>
  )
}

/** A link: to a page of the wiki, opened here; to a stored file, opened in the file viewer; or to
 * anywhere else, in a new tab. */
function Link({ href, children }: ComponentProps<'a'>) {
  const { tree, open } = useContext(Wiki)
  const page = linkedPage(href)
  const file = linkedFile(href)
  if (page !== null) {
    const title = tree?.get(page)?.title
    const gone = tree !== null && title === undefined
    return (
      <a
        href={pageUrl(page)}
        className={gone ? 'wk-link wk-link--gone' : 'wk-link'}
        title={gone ? 'This page was deleted' : title}
        onClick={(event) => {
          // Ctrl, Shift or the like: the browser opens it in a tab or window of its own.
          if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return
          event.preventDefault()
          open(page)
        }}
      >
        <FileText aria-hidden />
        {/* A bare URL reads as the page's title. */}
        {children === href && title ? title : children}
      </a>
    )
  }
  if (file !== null) {
    return (
      <a
        href={href}
        className="wk-link"
        onClick={(event) => {
          event.preventDefault()
          openFile(file, typeof children === 'string' ? children : '')
        }}
      >
        <Paperclip aria-hidden />
        {children}
      </a>
    )
  }
  return (
    <a href={href} target="_blank" rel="noreferrer">
      {children}
    </a>
  )
}

/** Raw HTML in the text isn't rendered (react-markdown's default), only shown as text. */
const components: Components = {
  a: ({ node: _node, ...props }) => <Link {...props} />,
  img: ({ node: _node, src, alt }) => <Image key={String(src)} src={typeof src === 'string' ? src : undefined} alt={alt} />,
  // A ```mermaid block is drawn as a diagram.
  pre: ({ node, ...props }) => {
    const source = mermaidSource(node)
    if (source !== null) return <MermaidBlock source={source} />
    return <pre {...props} />
  },
  // Wide tables scroll inside the page rather than stretching it.
  table: ({ node: _node, ...props }) => (
    <div className="wk-table">
      <table {...props} />
    </div>
  ),
}

const plugins = [remarkGfm]

/** Markdown with GitHub's extensions (tables, task lists, strikethrough). */
export const Markdown = memo(function Markdown({ text }: { text: string }) {
  return (
    <div className="wk-markdown">
      <ReactMarkdown remarkPlugins={plugins} components={components}>
        {text}
      </ReactMarkdown>
    </div>
  )
})
