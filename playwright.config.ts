import {defineConfig} from '@playwright/test'

export default defineConfig({
  testDir: './tests',
  testMatch: '**/*.spec.ts',
  webServer: {
    command: 'npx vite preview --host 127.0.0.1 --port 4173 --strictPort',
    url: 'http://127.0.0.1:4173',
  },
  use: {
    screenshot: 'on',
    baseURL: 'http://127.0.0.1:4173',
    browserName: process.platform === 'darwin' ? 'webkit' : 'chromium',
    viewport: {width: 960, height: 640},
    locale: 'zh-CN',
  },
})
