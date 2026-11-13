import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// `npm run dev -w packages/studio` serves the UI with hot reload; API and media go to a running
// `diff2demo studio --port 4545 --no-open` (the same server that serves the built UI in normal use).
const api = `http://127.0.0.1:${process.env.STUDIO_API_PORT ?? 4545}`;

export default defineConfig({
  plugins: [react()],
  server: {
    port: 5199,
    strictPort: true,
    proxy: { '/api': api, '/media': api },
  },
  build: { outDir: 'dist', emptyOutDir: true },
});
