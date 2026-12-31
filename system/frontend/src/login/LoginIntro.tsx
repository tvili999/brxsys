import { BrandMark } from '@brxsys/ui-kit'
import type { ReactNode } from 'react'

export function LoginIntro({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="login-intro">
      <BrandMark size={48} />
      <h1 className="bx-h1">{title}</h1>
      <p className="bx-lead">{children}</p>
    </div>
  )
}
