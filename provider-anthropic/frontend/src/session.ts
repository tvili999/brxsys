import { createSession } from '@brxsys/client'

/** This page's session: the signed-in user's token, from the frame embedding the page. */
export const session = createSession()
