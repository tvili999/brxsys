import { Pill } from '@brxsys/ui-kit'
import { TIERS, type Effort, type ModelChoice, type Provider, type Tier } from '../api'
import { Dropdown } from './Dropdown'
import { EFFORT_LABELS, TIER_LABELS, withEffort } from './models'

export type ModelPickerProps = {
  providers: Provider[]
  choice: ModelChoice
  onChoose: (choice: ModelChoice) => void
}

/** The session's provider, model and effort, for the composer's settings bar. */
export function ModelPicker({ providers, choice, onChoose }: ModelPickerProps) {
  const provider = providers.find((provider) => provider.id === choice.provider)
  const model = provider?.models.find((model) => model.id === choice.model)
  if (!provider || !model) return null

  return (
    <>
      <Dropdown
        label="Provider"
        value={provider.id}
        options={providers.map((provider) => ({
          value: provider.id,
          label: provider.name,
          extra: provider.dev && <Pill tone="blue">Dev</Pill>,
        }))}
        onChange={(id) => {
          // Another provider starts with its first model, keeping the effort where it can.
          const next = providers.find((provider) => provider.id === id)
          if (next?.models[0]) onChoose(withEffort(next.id, next.models[0], choice.effort))
        }}
      />
      <Dropdown
        label="Model"
        value={model.id}
        options={provider.models.map((model) => ({
          value: model.id,
          label: model.name,
          title: model.hint,
        }))}
        onChange={(id) => {
          const next = provider.models.find((model) => model.id === id)
          if (next) onChoose(withEffort(provider.id, next, choice.effort))
        }}
      />
      {choice.effort && model.efforts.length > 0 && (
        <Dropdown<Effort>
          label="Effort"
          value={choice.effort}
          options={model.efforts.map((effort) => ({ value: effort, label: EFFORT_LABELS[effort] }))}
          onChange={(effort) => onChoose({ ...choice, effort })}
        />
      )}
    </>
  )
}

export type TierPickerProps = {
  /** The tier the session's requests go to now; null before the first. */
  phase: Tier | null
  /** The tier chosen for the next request; null to go by the phase. */
  next: Tier | null
  onChoose: (next: Tier | null) => void
}

/** For a session on an auto model: the tier of its next request, by its phase (a turn plans until
 * a file is edited in it, then implements) unless chosen here. */
export function TierPicker({ phase, next, onChoose }: TierPickerProps) {
  const byPhase = `By phase${phase ? ` (${TIER_LABELS[phase]})` : ''}`
  return (
    <Dropdown<Tier | 'phase'>
      label="Next request"
      value={next ?? 'phase'}
      options={[
        { value: 'phase', label: byPhase, title: 'A new message plans; an edited file moves on to implementing.' },
        ...TIERS.map((tier) => ({ value: tier, label: TIER_LABELS[tier] })),
      ]}
      onChange={(value) => onChoose(value === 'phase' ? null : value)}
    />
  )
}
