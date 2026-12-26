import { Banner, Button } from '@brxsys/ui-kit'
import { Component, type ReactNode } from 'react'

/** Says so when the text's own chunk didn't load, e.g. offline, or failed. */
export class ChunkBoundary extends Component<{ children: ReactNode; note?: string }, { failed: boolean }> {
  state = { failed: false }

  static getDerivedStateFromError() {
    return { failed: true }
  }

  render() {
    if (!this.state.failed) return this.props.children
    return (
      <Banner title="Couldn't show the text" actions={<Button size="sm" onClick={() => window.location.reload()}>Reload</Button>}>
        {this.props.note}
      </Banner>
    )
  }
}
