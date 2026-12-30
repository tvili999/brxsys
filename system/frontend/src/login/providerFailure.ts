export type ProviderFailure =
  | 'unreachable'
  | 'expired'
  | 'cancelled'
  | 'not_in_group'
  | 'admin_not_connected'

export type FailureText = { title: string; nextStep: string }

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
    case 'expired':
      return {
        title: "This sign-in can't be finished",
        nextStep:
          'It took too long, or was started in another browser. Start again, and finish it in this browser.',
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
    case 'admin_not_connected':
      return {
        title: "The admin's account has to be connected first",
        nextStep: `The admin signs in with the password and connects ${providerName} in Settings > Account. Then try again.`,
      }
  }
}
