import { navigate } from '../router'
import { SETTINGS_SECTIONS, type SettingsSectionId } from './settings/sections'
import { SettingsLayout } from './settings/SettingsLayout'

export function SettingsPage({ section }: { section: SettingsSectionId }) {
  const current = SETTINGS_SECTIONS.find(({ id }) => id === section) ?? SETTINGS_SECTIONS[0]
  return (
    <SettingsLayout
      sections={SETTINGS_SECTIONS}
      current={current.id}
      onSelect={(id) => navigate(`/settings/${id}`)}
    >
      <current.Component />
    </SettingsLayout>
  )
}
