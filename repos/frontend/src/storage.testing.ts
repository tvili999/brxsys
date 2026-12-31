import type { Kept } from './kept'

/** A stand-in for the browser's storage. An entry can only grow by as many characters as there's `room` for. */
export function storage(): Kept & { all: Map<string, string>; room: number } {
  const all = new Map<string, string>()
  const size = (name: string) => (all.has(name) ? name.length + all.get(name)!.length : 0)
  return {
    all,
    room: Infinity,
    get length() {
      return all.size
    },
    key: (at) => [...all.keys()][at] ?? null,
    getItem: (name) => all.get(name) ?? null,
    setItem(name, value) {
      if (name.length + value.length - size(name) > this.room) throw new Error('full')
      all.set(name, value)
    },
    removeItem: (name) => void all.delete(name),
  }
}
