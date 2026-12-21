import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

export default defineConfig({
  plugins: [react()],
  // Two pages: the app, and the chat widget that other websites show in a frame.
  build: { assetsInlineLimit: 0, rollupOptions: { input: { main: 'index.html', embed: 'embed.html' } } },
  server: { fs: { allow: ['..'] }, proxy: { '/api': 'http://localhost:3568' } },
})
