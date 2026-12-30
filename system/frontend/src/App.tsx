import { useAuth } from './auth/AuthContext'
import { AppShell } from './components/AppShell'
import { LoadingPage } from './components/LoadingPage'
import { Redirect } from './components/Redirect'
import { CALLBACK_PATH } from './login/providerReturn'
import { ModalHost } from './modals/ModalHost'
import { NotificationsProvider } from './notifications/NotificationsProvider'
import { PagesProvider } from './package-pages/PagesProvider'
import { parsePageRoute } from './package-pages/routes'
import { HomePage } from './pages/HomePage'
import { LoginPage } from './pages/LoginPage'
import { NotFoundPage } from './pages/NotFoundPage'
import { PackagePage } from './pages/PackagePage'
import { PackageSettingsPage } from './pages/PackageSettingsPage'
import { ProviderReturnPage } from './pages/ProviderReturnPage'
import { SettingsPage } from './pages/SettingsPage'
import { parsePackageSettingsPath } from './pages/settings/package/sections'
import { SETTINGS_SECTIONS } from './pages/settings/sections'
import { useServiceWorkerToken } from './push'
import { usePath, useUrl } from './router'
import { useThemeColor } from './themeColor'

function Page({ path, url }: { path: string; url: string }) {
  if (path === '/') return <HomePage />
  if (path === '/settings' || path === '/settings/') {
    return <Redirect to={`/settings/${SETTINGS_SECTIONS[0].id}`} />
  }
  const section = SETTINGS_SECTIONS.find((section) => path === `/settings/${section.id}`)
  if (section) return <SettingsPage section={section.id} />
  const pkg = parsePackageSettingsPath(url)
  // Keyed by name, so another package's page starts fresh instead of showing this one's data.
  if (pkg) return <PackageSettingsPage key={pkg.name} name={pkg.name} view={pkg.view} />
  return <NotFoundPage />
}

function App() {
  const { status, token } = useAuth()
  const path = usePath()
  const url = useUrl()
  useThemeColor()
  useServiceWorkerToken(status === 'authenticated' ? token : null, status !== 'loading')

  if (path === CALLBACK_PATH) return <ProviderReturnPage />

  switch (status) {
    case 'loading':
      return <LoadingPage />
    case 'anonymous':
      return <LoginPage />
    case 'authenticated': {
      const page = parsePageRoute(url)
      // A package's settings page reaches down to the bottom, as the package's iframe fills it.
      const fill = 'page' in (parsePackageSettingsPath(url)?.view ?? {})
      return (
        <PagesProvider>
          <NotificationsProvider>
            <ModalHost>
              {page === null ? (
                <AppShell fill={fill}>
                  <Page path={path} url={url} />
                </AppShell>
              ) : (
                <AppShell fullBleed>
                  {/* Keyed by package, so another package gets a frame of its own. */}
                  <PackagePage key={page.pkg} pkg={page.pkg} path={page.path} />
                </AppShell>
              )}
            </ModalHost>
          </NotificationsProvider>
        </PagesProvider>
      )
    }
  }
}

export default App
