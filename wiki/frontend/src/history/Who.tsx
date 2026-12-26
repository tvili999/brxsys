import { Avatar } from '@brxsys/ui-kit'
import { MessageSquare, Sparkles } from '@brxsys/ui-kit/icons'
import type { Made } from './sessions'

export function WhoIcon({ username, made }: { username: string; made: Made }) {
  if (made.package === null) return <Avatar name={username} shape="circle" size={24} aria-hidden />
  return (
    <span className="wk-agent" aria-hidden>
      <Sparkles />
    </span>
  )
}

/** The session a change was made in: a link to it for those who can open it. */
export function SessionLink({ made, title }: { made: Made; title: string | undefined }) {
  if (made.package === null || made.session_id === null) return null
  if (title === undefined) return <span className="wk-session">Session {made.session_id}</span>
  return (
    // The whole shell goes there, not only this frame.
    <a className="wk-session" href={`/pages/${encodeURIComponent(made.package)}/#${made.session_id}`} target="_top">
      <MessageSquare aria-hidden />
      <span>{title}</span>
    </a>
  )
}
