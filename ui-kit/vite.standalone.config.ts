import { defineConfig } from 'vite'

// Builds dist/standalone.css: the kit's styles as one file that loads nothing, for pages without a
// bundler or a network. The fonts are in it as data: URLs.
export default defineConfig({
  build: {
    assetsInlineLimit: Number.MAX_SAFE_INTEGER,
    rollupOptions: {
      input: 'src/styles/standalone.css',
      output: { assetFileNames: '[name][extname]' },
    },
  },
})
