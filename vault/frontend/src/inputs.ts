/** Tells password managers to leave a control alone: these aren't the user's logins. */
export const IGNORED = { 'data-bwignore': 'true', 'data-1p-ignore': 'true', 'data-lpignore': 'true' }

/** Keeps phone keyboards from capitalizing or "correcting" names and secrets as they're typed. */
export const LITERAL = { autoCapitalize: 'off', autoCorrect: 'off', spellCheck: false } as const
