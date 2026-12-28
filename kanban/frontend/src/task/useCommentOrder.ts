import { useState } from 'react'
import type { CommentOrder } from './timeline'

const KEY = 'kanban.comment-order'

function read(): CommentOrder {
  try {
    return localStorage.getItem(KEY) === 'newest' ? 'newest' : 'oldest'
  } catch {
    return 'oldest'
  }
}

/** Which comments come first, remembered in this browser. */
export function useCommentOrder() {
  const [order, setOrder] = useState(read)
  const toggle = () => {
    const next = order === 'oldest' ? 'newest' : 'oldest'
    setOrder(next)
    try {
      localStorage.setItem(KEY, next)
    } catch {
      // Only remembered for this visit.
    }
  }
  return [order, toggle] as const
}
