import { Button } from '@brxsys/ui-kit'
import { GitCommitHorizontal, ListTree, MessageSquare } from '@brxsys/ui-kit/icons'

type Part = { count: number; onOpen: () => void } | null

export function BottomBar({ files, comments, commits }: { files: Part; comments: Part; commits: Part }) {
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
      {commits && (
        <Button block icon={<GitCommitHorizontal />} onClick={commits.onOpen}>
          Commits {commits.count}
        </Button>
      )}
    </div>
  )
}

export type BottomBarPart = Part
