import { ChevronDown, Code, FileText, Image as ImageIcon, List, ListChecks, ListOrdered, Minus, Paperclip, Plus, Quote, Table, Workflow } from '@brxsys/ui-kit/icons'
import type { Command, EditorState } from 'prosemirror-state'
import { addColumnAfter, addColumnBefore, addRowAfter, addRowBefore, deleteColumn, deleteRow, deleteTable, isInTable } from 'prosemirror-tables'
import type { EditorView } from 'prosemirror-view'
import { useRef, type ReactNode } from 'react'
import { Menu, MenuItem } from '../Menu'
import { alignColumns, alignOf, insertBlock, makeList, makeQuote, newTable } from './commands'
import { schema } from './schema'

const n = schema.nodes
/** A small one to start from, which also shows how it's written. */
const DIAGRAM = 'graph TD\n  A[Start] --> B[End]'

const BLOCKS: { label: string; icon: ReactNode; command: Command }[] = [
  { label: 'Bulleted list', icon: <List aria-hidden />, command: makeList(n.bullet_list) },
  { label: 'Numbered list', icon: <ListOrdered aria-hidden />, command: makeList(n.ordered_list) },
  { label: 'Task list', icon: <ListChecks aria-hidden />, command: makeList(n.bullet_list, false) },
  { label: 'Quote', icon: <Quote aria-hidden />, command: makeQuote },
  { label: 'Table', icon: <Table aria-hidden />, command: (state, dispatch) => insertBlock(newTable(['', '', ''], 2))(state, dispatch) },
  { label: 'Code', icon: <Code aria-hidden />, command: insertBlock(n.code_block.create()) },
  { label: 'Diagram', icon: <Workflow aria-hidden />, command: insertBlock(n.code_block.create({ lang: 'mermaid' }, schema.text(DIAGRAM))) },
  { label: 'Divider', icon: <Minus aria-hidden />, command: insertBlock(n.horizontal_rule.create()) },
]

/** What can be put in the text without knowing its Markdown, where the cursor is or was last. */
export function InsertMenu({ view, onFiles }: { view: EditorView; onFiles: (files: File[]) => void }) {
  const images = useRef<HTMLInputElement>(null)
  const files = useRef<HTMLInputElement>(null)
  return (
    <>
      <Menu label="Insert" button={<Plus aria-hidden />} buttonClassName="wk-menu-button">
        {(close) => {
          const run = (command: Command) => () => {
            close()
            command(view.state, view.dispatch, view)
            view.focus()
          }
          return (
            <>
              <MenuItem lead={<ImageIcon aria-hidden />} onClick={() => (close(), images.current?.click())}>
                Image
              </MenuItem>
              <MenuItem lead={<Paperclip aria-hidden />} onClick={() => (close(), files.current?.click())}>
                File
              </MenuItem>
              <MenuItem lead={<FileText aria-hidden />} onClick={run((state, dispatch) => (dispatch?.(state.tr.insertText('[[').scrollIntoView()), true))}>
                Link to a page
              </MenuItem>
              {BLOCKS.map(({ label, icon, command }) => (
                <MenuItem key={label} lead={icon} onClick={run(command)}>
                  {label}
                </MenuItem>
              ))}
            </>
          )
        }}
      </Menu>
      {[images, files].map((ref, index) => (
        <input
          key={index}
          ref={ref}
          type="file"
          multiple
          hidden
          accept={index === 0 ? 'image/*' : undefined}
          onChange={(event) => {
            onFiles([...(event.target.files ?? [])])
            event.target.value = ''
          }}
        />
      ))}
    </>
  )
}

/** The rows and columns of the table the cursor is in. */
export function TableMenu({ view, state }: { view: EditorView; state: EditorState }) {
  if (!isInTable(state)) return null
  const align = alignOf(state)
  return (
    <Menu label="Table" button={<>Table <ChevronDown aria-hidden /></>} buttonClassName="wk-table-button">
      {(close) => {
        const item = (label: string, command: Command, danger = false) => (
          <MenuItem
            className={danger ? 'menu-item--danger' : undefined}
            onClick={() => {
              close()
              command(view.state, view.dispatch, view)
              view.focus()
            }}
          >
            {label}
          </MenuItem>
        )
        return (
          <>
            {item('Row above', addRowBefore)}
            {item('Row below', addRowAfter)}
            {item('Column before', addColumnBefore)}
            {item('Column after', addColumnAfter)}
            {align !== 'left' && align !== null && item('Align left', alignColumns(null))}
            {align !== 'center' && item('Align to the middle', alignColumns('center'))}
            {align !== 'right' && item('Align right', alignColumns('right'))}
            {item('Delete row', deleteRow, true)}
            {item('Delete column', deleteColumn, true)}
            {item('Delete table', deleteTable, true)}
          </>
        )
      }}
    </Menu>
  )
}
