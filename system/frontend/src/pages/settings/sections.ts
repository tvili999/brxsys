import { Bell, Box, Cable, CircleUser, KeyRound, PanelsTopLeft } from '@brxsys/ui-kit/icons'
import { AccountSection } from './AccountSection'
import { ApiTokensSection } from './ApiTokensSection'
import { DevTunnelsSection } from './DevTunnelsSection'
import { NotificationsSection } from './NotificationsSection'
import { PackagesSection } from './PackagesSection'
import { PagesSection } from './PagesSection'

/** Settings sections in menu order; each is a page at /settings/<id>. */
export const SETTINGS_SECTIONS = [
  { id: 'account', label: 'Account', Icon: CircleUser, Component: AccountSection },
  { id: 'pages', label: 'Pages', Icon: PanelsTopLeft, Component: PagesSection },
  { id: 'packages', label: 'Packages', Icon: Box, Component: PackagesSection },
  { id: 'dev-tunnels', label: 'Dev tunnels', Icon: Cable, Component: DevTunnelsSection },
  { id: 'api-tokens', label: 'API tokens', Icon: KeyRound, Component: ApiTokensSection },
  { id: 'notifications', label: 'Notifications', Icon: Bell, Component: NotificationsSection },
] as const

export type SettingsSectionId = (typeof SETTINGS_SECTIONS)[number]['id']
