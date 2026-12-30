import { Button } from '@brxsys/ui-kit'
import { ListTree, MessageSquare } from '@brxsys/ui-kit/icons'

type Part = { count: number; onOpen: () => void } | null

export function BottomBar({ files, comments }: { files: Part; comments: Part }) {
  return (
    <div className="bottom-bar">
      {files && (
        <Button block icon={<ListTree />} onClick={files.onOpen}>
          Files {files.count}
        </Button>
      )}
      {comments && (
        <Button block icon={<MessageSquare />} onClick={comments.onOpen}>
          Comments {comments.count}
        </Button>
      )}
    </div>
  )
}
