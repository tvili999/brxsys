import type { IncomingMessage } from 'node:http'
import react from '@vitejs/plugin-react'
import { defineConfig, type Plugin } from 'vite'

const backendUrl = process.env.BACKEND_URL ?? 'http://127.0.0.1:3000'
// Where the app is served in dev, e.g. /pkg/dev_demo_app/ through a dev tunnel.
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

// https://vite.dev/config/
export default defineConfig(({ command }) => ({
  // The build uses relative URLs, so it works under whatever path the system serves it at.
  base: command === 'serve' ? publicPath : './',
  plugins: [react(), restorePublicPath(publicPath)],
  resolve: {
    // @brxsys/ui-kit is linked from the workspace; make sure it shares this app's React.
    dedupe: ['react', 'react-dom'],
  },
  server: {
    host: '0.0.0.0',
    port: Number(process.env.FRONTEND_PORT ?? 5173),
    strictPort: true,
    // Requests arrive through the dev tunnel with the host of whoever calls: the system's address
    // for other packages' backends (e.g. the agent's, for the UIs). The port isn't published, so
    // the tunnel is the only way in.
    allowedHosts: true,
    proxy: {
      [`${publicPath}api`]: {
        target: backendUrl,
        rewrite: (path) => path.slice(publicPath.length - 1),
      },
      // Its tab in the kanban's tasks (see the backend's task_view.rs).
      [`${publicPath}task-view/`]: {
        target: backendUrl,
        rewrite: (path) => path.slice(publicPath.length - 1),
      },
      // The UIs it has for the agent's chat (see the backend's ui.rs).
      [`${publicPath}ai/`]: {
        target: backendUrl,
        rewrite: (path) => path.slice(publicPath.length - 1),
      },
    },
  },
}))
