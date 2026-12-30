import { ApiError } from '../api'

export const PROVIDER_FAILURES = [
  'unreachable',
  'invalid_answer',
  'expired',
  'cancelled',
  'not_in_group',
  'not_connected',
  'admin_not_connected',
  'belongs_to_another_user',
  'other_account_connected',
  'system_unreachable',
] as const

export type ProviderFailure = (typeof PROVIDER_FAILURES)[number]

export function isProviderFailure(value: unknown): value is ProviderFailure {
  return PROVIDER_FAILURES.some((failure) => failure === value)
}

export type FailureText = { title: string; nextStep: string }

export const SYSTEM_UNREACHABLE: FailureText = {
  title: "This system doesn't answer",
  nextStep: 'Try again in a moment.',
}

export function providerFailureText(
  failure: ProviderFailure,
  { providerName, passwordInstead }: { providerName: string; passwordInstead: boolean },
): FailureText {
  switch (failure) {
    case 'unreachable':
      return {
        title: `${providerName} can't be reached`,
        nextStep: passwordInstead
          ? 'Try again in a moment, or sign in with your password.'
          : `Try again in a moment. If it keeps happening, check that ${providerName} is running.`,
      }
    case 'invalid_answer':
      return {
        title: `${providerName} couldn't confirm your account`,
        nextStep: "Try again. If it keeps happening, the system's log says what was wrong.",
      }
    case 'expired':
      return {
        title: "This sign-in can't be finished",
        nextStep:
          'It took too long, was interrupted, or was started in another browser. Start again, and finish it in this browser.',
      }
    case 'cancelled':
      return {
        title: 'Sign-in cancelled',
        nextStep: `Continue with ${providerName} to try again.`,
      }
    case 'not_in_group':
      return {
        title: "Your account doesn't have access",
        nextStep: `It isn't in the group that can use this system. Ask whoever manages ${providerName} to add it, then try again.`,
      }
    case 'not_connected':
      return {
        title: "Your account isn't connected yet",
        nextStep: passwordInstead
          ? `Sign in with your password and connect ${providerName} in Settings > Account. Then try again.`
          : 'Only connected accounts can sign in, and password login is off. Ask whoever runs this system for access.',
      }
    case 'admin_not_connected':
      return {
        title: "The admin's account has to be connected first",
        nextStep: `The admin signs in with the password and connects ${providerName} in Settings > Account. Then try again.`,
      }
    case 'belongs_to_another_user':
      return {
        title: 'This account belongs to another user',
        nextStep: `It's connected to someone else on this system. Sign in to ${providerName} with your own account, then try again.`,
      }
    case 'other_account_connected':
      return {
        title: 'Another account is connected already',
        nextStep: 'Disconnect it first, then connect the new one.',
      }
    case 'system_unreachable':
      return SYSTEM_UNREACHABLE
  }
}

export function failureOf(err: unknown): ProviderFailure {
  return err instanceof ApiError && isProviderFailure(err.failure)
    ? err.failure
    : 'system_unreachable'
}
