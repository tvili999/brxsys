import '@brxsys/ui-kit/styles.css'
import { Container, PageHeader } from '@brxsys/ui-kit'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <Container>
      <PageHeader title="Merge requests" />
    </Container>
  </StrictMode>,
)
