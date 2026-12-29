import { createSession } from '@brxsys/client'

/** This page's session: the signed-in user's token, from the frame embedding the page. */
export const session = createSession()

/** Answers the token requests of the iframes this page embeds (a step's session in the agent), each
 * with a token for its own package. */
export const frameHost = session.frameHost()
