/** The part of the browser's storage that's needed. */
export type Kept = Pick<Storage, 'length' | 'key' | 'getItem' | 'setItem' | 'removeItem'>

/** What the names of this package's entries in the browser's storage start with. */
export const OURS = 'brxsys.repos.'
/** The same from when the package had another name. What's still there is taken over. */
export const FORMER = 'brxsys.merge-requests.'

/** Null when it's switched off. */
export function browserStorage(): Kept | null {
  try {
    return window.localStorage
  } catch {
    return null
  }
}
