import { webAddress } from './contract'
import { askableAddress, chooseProvider, fitOf, type Known } from './open'

export type Host = { address: string; provider: Known }

export function hostName(address: string): string {
  const url = webAddress(address)
  return url ? url.host + url.pathname.replace(/\/+$/, '') : address
}

export function hostOf(project: string, providers: Known[]): Host | null {
  const address = askableAddress(project)
  const provider = address && chooseProvider(address, providers)
  if (!provider?.projects) return null
  const [closest] = [...provider.addresses].sort((a, b) => fitOf(address!, b) - fitOf(address!, a))
  return { address: closest, provider }
}

export function hostsOf(providers: Known[]): Host[] {
  const all = providers.flatMap((provider) => (provider.projects ? provider.addresses : []))
  const own = [...new Set(all)].map((address) => hostOf(address, providers))
  const found = own.filter((host, at) => host !== null && own.findIndex((other) => other?.address === host.address) === at)
  return (found as Host[]).sort((a, b) => hostName(a.address).localeCompare(hostName(b.address)))
}
