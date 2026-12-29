import type { Comment } from '../api'

/** Which comments come first. */
export type CommentOrder = 'oldest' | 'newest'

/** The conversation in the order it's read in. */
export function orderComments(comments: Comment[], order: CommentOrder): Comment[] {
  const oldest = [...comments].sort((a, b) => a.created_at.localeCompare(b.created_at))
  return order === 'oldest' ? oldest : oldest.reverse()
}
