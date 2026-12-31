/** Between this browser's tabs: a server's id, once the user's account at it is connected. One
 *  channel for both ways, as what a page says on it doesn't come back to that page. */
const channel = new BroadcastChannel('review-gitlab:connected')

export const announceConnected = (server: number) => channel.postMessage(server)

/** Calls back when an account is connected in another tab. Returns how to stop that. */
export function onConnectedElsewhere(server: number, then: () => void): () => void {
  const listen = (event: MessageEvent) => {
    if (event.data === server) then()
  }
  channel.addEventListener('message', listen)
  return () => channel.removeEventListener('message', listen)
}
