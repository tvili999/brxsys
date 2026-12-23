import { createSession } from '@brxsys/client'

/** This page's session: the signed-in user's token, from the frame embedding the page. */
export const session = createSession()

/** Gives the packages' pages this page embeds (UIs in replies) the user's token for their package. */
export const frameHost = session.frameHost()
