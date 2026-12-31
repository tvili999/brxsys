/** How many lines were added and removed. None of a kind isn't said. */
export function LineCounts({ added, removed }: { added: number | null; removed: number | null }) {
  if (!added && !removed) return null
  return (
    <span className="line-counts">
      {!!added && (
        <span className="line-counts-added">
          +{added}
          <span className="bx-visually-hidden"> lines added</span>
        </span>
      )}
      {!!removed && (
        <span className="line-counts-removed">
          −{removed}
          <span className="bx-visually-hidden"> lines removed</span>
        </span>
      )}
    </span>
  )
}
