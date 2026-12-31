import { ExternalLink } from '@brxsys/ui-kit/icons'

export function HostLink({ href, name }: { href: string; name: string }) {
  return (
    <a className="summary-link" href={href} target="_blank" rel="noreferrer">
      <ExternalLink aria-hidden />
      <span>Open in {name}</span>
    </a>
  )
}
