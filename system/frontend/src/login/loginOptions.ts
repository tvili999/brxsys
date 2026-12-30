export type IdentityProvider = { name: string }

export type LoginOptions =
  | { passwordLogin: true; provider: IdentityProvider | null }
  | { passwordLogin: false; provider: IdentityProvider }
