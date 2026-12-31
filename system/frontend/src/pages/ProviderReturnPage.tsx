import { LoadingPage } from '../components/LoadingPage'
import { ProviderReturnView } from '../login/ProviderReturnView'
import { useLoginOptions } from '../login/useLoginOptions'
import { useProviderReturn } from '../login/useProviderReturn'

export function ProviderReturnPage() {
  const options = useLoginOptions()
  useProviderReturn()
  return options?.provider ? <ProviderReturnView provider={options.provider} /> : <LoadingPage />
}
