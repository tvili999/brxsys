import { copyText, useToast } from '@brxsys/ui-kit'

/** Copies the task's link, and says so. */
export function useCopyLink(fail: (err: unknown) => void) {
  const toast = useToast()
  return () => {
    // The shell's address, which opens the task in the system; the frame's own if it's not
    // reachable.
    let url = window.location.href
    try {
      url = window.parent.location.href
    } catch {
      // Another origin: keep the frame's.
    }
    void copyText(url).then(() => toast({ tone: 'green', message: 'Link copied' }), fail)
  }
}
