import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// Wersja kompilacji w stopce: DDMMRRRR-GGMM (czas lokalny budowania), np. 15112026-1513.
const now = new Date();
const two = (value: number) => String(value).padStart(2, '0');
const build = `${two(now.getDate())}${two(now.getMonth() + 1)}${now.getFullYear()}-${two(now.getHours())}${two(now.getMinutes())}`;

export default defineConfig({
  plugins: [react()],
  define: { __APP_BUILD__: JSON.stringify(build) },
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: '127.0.0.1' },
  envPrefix: ['VITE_', 'TAURI_ENV_*'],
  build: { target: 'es2022', sourcemap: false },
});
