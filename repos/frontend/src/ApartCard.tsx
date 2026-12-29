import { ChevronDown, ChevronRight } from '@brxsys/ui-kit/icons'
import { countComments, type Thing } from './grouped'
import { Things } from './Things'

/** What's said about the whole merge request, and about files that aren't in it any more. */
export function ApartCard({ things, open, onOpen }: { things: Thing[]; open: boolean; onOpen: (open: boolean) => void }) {
  if (things.length === 0) return null
  const comments = things.reduce((sum, { discussion }) => sum + (discussion?.comments.length ?? 0), 0)
  return (
    <section className="file apart" aria-label="Comments on the whole merge request">
      <div className="file-head">
        <button type="button" className="file-fold" aria-expanded={open} onClick={() => onOpen(!open)}>
          {open ? <ChevronDown aria-hidden /> : <ChevronRight aria-hidden />}
          <strong>On the whole merge request</strong>
        </button>
        {comments > 0 && <span className="apart-count">{countComments(comments)}</span>}
      </div>
      {open && (
        <div className="line-talk">
          <Things things={things} />
        </div>
      )}
    </section>
  )
}
