import { defineConfig } from 'vite';
import legacy from '@vitejs/plugin-legacy';

export default defineConfig({
  base: '/',
  plugins: [
    // Older LG webOS 4.5 TVs run Chrome 53 inside the web app manager, which cannot execute
    // `<script type="module">`. The legacy plugin emits a transpiled + polyfilled `nomodule`
    // fallback bundle that old Smart-TV engines run, while modern browsers keep the fast ESM build.
    legacy({
      targets: ['chrome >= 53', 'safari >= 11'],
      modernPolyfills: false,
      renderLegacyChunks: true,
    }),
  ],
  server: {
    port: 5173,
    proxy: {
      '/api': {
        target: 'http://127.0.0.1:8484',
        changeOrigin: true,
      },
    },
  },
  build: {
    target: 'chrome64',
    cssTarget: 'chrome53',
    outDir: 'dist',
    emptyOutDir: true,
    sourcemap: false,
  },
});
