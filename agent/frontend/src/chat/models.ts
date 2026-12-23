import type { Approvals, Effort, ModelChoice, Provider, ServedBy, Session, Tier } from '../api'

const LAST_KEY = 'agent.last-model'

export const EFFORT_LABELS: Record<Effort, string> = {
  low: 'Low',
  medium: 'Medium',
  high: 'High',
  xhigh: 'Extra high',
  max: 'Max',
}

export const APPROVALS_LABELS: Record<Approvals, string> = {
  normal: 'Normal',
  relaxed: 'Relaxed',
}

export const TIER_LABELS: Record<Tier, string> = {
  plan: 'Plan',
  implement: 'Implement',
}

/** Whether the choice is an auto model, whose requests go to the route of a tier. */
export function isAutoModel(providers: Provider[], choice: ModelChoice | null): boolean {
  const provider = providers.find((provider) => provider.id === choice?.provider)
  return !!choice && !!provider?.auto_models?.includes(choice.model)
}

/** What answered a reply, in a line: an auto model's tier, then the provider and the model, by
 * its name while the provider still offers it, e.g. `plan · claude-code / Opus 5.5`. */
export function servedByLabel(served: ServedBy, providers: Provider[]): string {
  const provider = providers.find((provider) => provider.id === served.provider)
  const model = provider?.models.find((model) => model.id === served.model)
  const what = `${served.provider} / ${model?.name ?? served.model}`
  return served.tier ? `${served.tier} · ${what}` : what
}

/**
 * What to talk to, among what the providers offer now: the wanted choice when it's there (with
 * its effort if the model takes it, else the model's default), then the default model from the
 * settings (for a new session), then the last one used on this browser, then the first model. Null
 * when there are no models.
 */
export function resolveChoice(
  providers: Provider[],
  wanted: Partial<ModelChoice> | null,
  defaultChoice: ModelChoice | null = null,
): ModelChoice | null {
  for (const candidate of [wanted, defaultChoice, readLast()]) {
    const provider = providers.find((provider) => provider.id === candidate?.provider)
    const model = provider?.models.find((model) => model.id === candidate?.model)
    if (provider && model) return withEffort(provider.id, model, candidate?.effort ?? null)
  }
  const provider = providers[0]
  return provider?.models[0] ? withEffort(provider.id, provider.models[0], null) : null
}

export function withEffort(provider: string, model: Provider['models'][number], effort: Effort | null): ModelChoice {
  return {
    provider,
    model: model.id,
    effort: effort && model.efforts.includes(effort) ? effort : model.default_effort,
  }
}

/** A session's stored choice, if it has one. */
export function sessionChoice(session: Session | undefined): Partial<ModelChoice> | null {
  return session?.provider && session.model
    ? { provider: session.provider, model: session.model, effort: session.effort }
    : null
}

/** The choice for new sessions when the settings have no default model: the last one made, on
 * this browser. */
export function rememberChoice(choice: ModelChoice) {
  try {
    localStorage.setItem(LAST_KEY, JSON.stringify(choice))
  } catch {
    // Only for this visit.
  }
}

function readLast(): Partial<ModelChoice> | null {
  try {
    return JSON.parse(localStorage.getItem(LAST_KEY) ?? 'null') as Partial<ModelChoice> | null
  } catch {
    return null
  }
}

export function sameChoice(a: ModelChoice | null, b: ModelChoice | null) {
  return a?.provider === b?.provider && a?.model === b?.model && a?.effort === b?.effort
}

/** The provider and model of a choice, if a provider offers it now. */
export function offered(providers: Provider[], choice: ModelChoice | null) {
  const provider = providers.find((provider) => provider.id === choice?.provider)
  const model = provider?.models.find((model) => model.id === choice?.model)
  return provider && model ? { provider, model } : null
}
