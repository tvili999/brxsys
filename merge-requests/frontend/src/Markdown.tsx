import { createContext, memo, use, type ReactNode } from 'react'
import ReactMarkdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { linkIn } from './excerpt'

const InLink = createContext(false)

/** A link, always in a new tab. One that leads nowhere, or is in another one, is only its text. */
function Link({ base, href, children }: { base: string; href?: string; children?: ReactNode }) {
  const inLink = use(InLink)
  const address = linkIn(base, href)
  if (!address || inLink) return <span>{children}</span>
  return (
    <a href={address} target="_blank" rel="noopener noreferrer">
      <InLink value={true}>{children}</InLink>
    </a>
  )
}

/**
 * A comment's Markdown. HTML in it is shown as text. Images aren't loaded, only linked: many need a
 * login at the service, and the others would tell whoever has them who read the comment.
 */
export const Markdown = memo(function Markdown({ text, base }: { text: string; base: string }) {
  const components: Components = {
    a: ({ href, children }) => <Link base={base} href={href}>{children}</Link>,
    img: ({ src, alt }) => <Link base={base} href={typeof src === 'string' ? src : undefined}>{alt || 'Image'}</Link>,
    // The box of a task in a list, the only field that Markdown has.
    input: ({ checked }) => <span role="img" aria-label={checked ? 'Done' : 'Not done'}>{checked ? '☑' : '☐'}</span>,
  }
  return (
    <div className="markdown">
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
        {text}
      </ReactMarkdown>
    </div>
  )
})
