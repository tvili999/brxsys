import { useEffect, useState } from 'react'
import { navigate, useUrl } from '../router'
import type { ProviderFailure } from './providerFailure'
import { failureIn, withoutFailure } from './providerReturn'

export function useReturnedFailure(): ProviderFailure | null {
  const url = useUrl()
  const [failure] = useState(() => failureIn(url))

  useEffect(() => {
    if (failure) navigate(withoutFailure(url), { replace: true })
  }, [failure, url])

  return failure
}
