import { fileURLToPath } from 'node:url';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [tailwindcss(), svelte()],
  // 桌面壳可能以本地文件方式载入，移动端由内嵌服务托管，相对路径两边都能用
  base: './',
  resolve: {
    alias: { $lib: fileURLToPath(new URL('./src/lib', import.meta.url)) },
  },
  server: {
    port: 5173,
    proxy: {
      '/api': { target: 'http://127.0.0.1:18765', changeOrigin: true, ws: true },
    },
  },
  // 第三方版权声明保留，但去重后集中到文件末尾：图标库每个文件都带一份长声明，内联会让主包多出上百 kB
  esbuild: { legalComments: 'eof' },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'es2022',
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (/[\\/]node_modules[\\/]svelte[\\/]/.test(id)) {
            return 'vendor-svelte';
          }
        },
      },
    },
  },
});
