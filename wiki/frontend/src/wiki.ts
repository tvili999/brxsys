import { createContext } from 'react'
import type { Tree } from './tree'

/** What links between pages need: the pages' titles, and how to go to one. */
export const Wiki = createContext<{ tree: Tree | null; open: (id: number, heading?: string | null) => void }>({ tree: null, open: () => {} })
