import { vi } from 'vitest'

vi.stubGlobal('localStorage', { getItem: () => 'light' })
vi.stubGlobal('document', { documentElement: { dataset: {} } })
