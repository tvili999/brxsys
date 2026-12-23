import type { IncomingMessage } from 'node:http'
import react from '@vitejs/plugin-react'
import { defineConfig, type Plugin } from 'vite'

const backendUrl = process.env.BACKEND_URL ?? 'http://127.0.0.1:3000'
// Where the app is served in dev, e.g. /pkg/dev_vault/ through a dev tunnel.
const publicPath = process.env.BRXSYS_PUBLIC_PATH ?? '/'

// The system's proxy strips /pkg/<name> before requests reach the app, but the dev server only
// serves its pages, modules and HMR socket under its base. This puts the prefix back.
function restorePublicPath(base: string): Plugin {
  const restore = (req: IncomingMessage) => {
    if (req.url && !req.url.startsWith(base)) req.url = base + req.url.slice(1)
  }
  return {
    name: 'restore-public-path',
    apply: 'serve',
    configureServer(server) {
      server.httpServer?.prependListener('upgrade', restore)
      server.middlewares.use((req, _res, next) => {
        restore(req)
        next()
      })
    },
  }
}

// The app's routes are paths under where it's served (e.g. /pkg/dev_computer-use/env/desk),
// so its URLs resolve from a <base> at that path, as the backend sets in the build's page.
function baseTag(base: string): Plugin {
  return {
    name: 'base-tag',
    apply: 'serve',
    transformIndexHtml: (html) => html.replace('<head>', `<head>\n    <base href="${base}" />`),
  }
}

// https://vite.dev/config/
export default defineConfig(({ command }) => ({
  // The build uses relative URLs, so it works under whatever path the system serves it at.
  base: command === 'serve' ? publicPath : './',
  plugins: [react(), restorePublicPath(publicPath), baseTag(publicPath)],
  resolve: {
    // @brxsys/ui-kit is linked from the workspace; make sure it shares this app's React.
    dedupe: ['react', 'react-dom'],
  },
  server: {
    host: '0.0.0.0',
    port: Number(process.env.FRONTEND_PORT ?? 5173),
    strictPort: true,
    // The dev server is only reached through the dev tunnel, and other packages call it
    // with the system's host, e.g. brxsys-system:8080, which Vite refuses by default.
    allowedHosts: true,
    // The backend serves the app's API (api/) and the skills API (ai/) for the agent.
    proxy: Object.fromEntries(
      ['api', 'ai/'].map((prefix) => [
        `${publicPath}${prefix}`,
        { target: backendUrl, rewrite: (path: string) => path.slice(publicPath.length - 1) },
      ]),
    ),
  },
}))
