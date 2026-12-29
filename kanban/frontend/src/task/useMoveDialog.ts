import { useEffect, useState } from 'react'
import { api, type Board, type Column } from '../api'

/** Where the task moves to: another board, and one of its columns. */
export function useMoveDialog(open: boolean, current: number, boards: Board[]) {
  const others = boards.filter((b) => b.id !== current)
  const [board, setBoard] = useState<number | null>(null)
  const [columns, setColumns] = useState<Column[]>([])
  const [column, setColumn] = useState<number | null>(null)
  useEffect(() => {
    if (open) setBoard(others[0]?.id ?? null)
  }, [open]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (board === null) return
    let live = true
    api.board(board).then((view) => {
      if (!live) return
      setColumns(view.columns)
      setColumn(view.columns[0]?.id ?? null)
    })
    return () => {
      live = false
    }
  }, [board])
  return { others, board, setBoard, columns, column, setColumn }
}
