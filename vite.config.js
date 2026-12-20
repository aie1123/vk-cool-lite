import { defineConfig } from 'vite';

export default defineConfig({
  build: {
    rollupOptions: { input: { cooler: 'index.html', vk03: 'vk03.html' } },
  },
});
