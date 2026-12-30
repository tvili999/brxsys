import { navigate, useUrl } from '../router'
import { useThemeColor } from '../themeColor'
import { LoginScene } from './LoginScene'
import { PreviewBar } from './PreviewBar'
import { previewStateOf } from './previewStates'

const PATH = '/login-preview'

export function LoginPreviewPage() {
  const state = previewStateOf(new URL(useUrl(), window.location.origin).search)
  useThemeColor()
  return (
    <div className="login-preview">
      <PreviewBar
        state={state}
        onSelect={(id) => navigate(`${PATH}?state=${id}`, { replace: true })}
      />
      <LoginScene key={state.id} state={state} />
    </div>
  )
}
