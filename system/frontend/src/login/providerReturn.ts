import { isProviderFailure, type ProviderFailure } from './providerFailure'

export const CALLBACK_PATH = '/login/callback'
const FAILURE_PARAMETER = 'login_failure'

export type ProviderAnswer = { code: string; state: string }

export type ProviderReturn = { answer: ProviderAnswer } | { failure: ProviderFailure }

export function providerReturnIn(search: string): ProviderReturn {
  const parameters = new URLSearchParams(search)
  const error = parameters.get('error')
  if (error) return { failure: error === 'access_denied' ? 'cancelled' : 'invalid_answer' }
  const code = parameters.get('code')
  const state = parameters.get('state')
  return code && state ? { answer: { code, state } } : { failure: 'expired' }
}

export function withFailure(path: string, failure: ProviderFailure): string {
  return `${path}?${FAILURE_PARAMETER}=${failure}`
}

export function failureIn(url: string): ProviderFailure | null {
  const failure = parsed(url).searchParams.get(FAILURE_PARAMETER)
  return isProviderFailure(failure) ? failure : null
}

export function withoutFailure(url: string): string {
  const { pathname, searchParams, hash } = parsed(url)
  searchParams.delete(FAILURE_PARAMETER)
  const search = searchParams.toString()
  return pathname + (search && `?${search}`) + hash
}

function parsed(url: string): URL {
  return new URL(url, 'http://localhost')
}
