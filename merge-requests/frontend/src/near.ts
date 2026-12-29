/** How far outside the window something is drawn or asked for. */
export const NEAR_PX = 1500

const watched = new WeakMap<Element, (near: boolean) => void>()
let observer: IntersectionObserver | null = null

/** Tells when the element comes near the window and when it leaves. One observer watches them all. */
export function watch(element: Element, onChange: (near: boolean) => void): () => void {
  // The document as the root: in a frame, the margin wouldn't count without it.
  observer ??= new IntersectionObserver(
    (entries) => entries.forEach((entry) => watched.get(entry.target)?.(entry.isIntersecting)),
    { root: document, rootMargin: `${NEAR_PX}px 0px` },
  )
  watched.set(element, onChange)
  observer.observe(element)
  return () => {
    watched.delete(element)
    observer?.unobserve(element)
  }
}
