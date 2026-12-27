const mac = /^(Mac|iP)/.test(navigator.platform)

/** The search window's key, as it's written on this computer's keyboard. */
export const SEARCH_KEY = mac ? '⌘ K' : 'Ctrl K'

/** On a Mac Ctrl K deletes the rest of the line, so there it's only Cmd K. */
export const isSearchKey = (event: KeyboardEvent) =>
  (mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === 'k'
