import { createHash } from 'node:crypto';
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Plugin } from 'vite';
import { defineConfig } from 'vitest/config';

/** The demo gateway, or the one named by `HP_GATEWAY`. It accepts its own address only. */
const gateway = process.env['HP_GATEWAY'] ?? 'http://127.0.0.1:7431';
const proxied = { target: gateway, changeOrigin: true, headers: { origin: gateway } };

/** Gives the service worker the files of the shell, and a cache name that follows them. */
function shellList(): Plugin {
  let out = 'dist';
  return {
    name: 'hp-shell-list',
    apply: 'build',
    configResolved(config) {
      out = config.build.outDir;
    },
    closeBundle() {
      const assets = readdirSync(join(out, 'assets')).map((name) => `/assets/${name}`);
      const files = ['/', '/look.js', '/theme.css', '/manifest.webmanifest', '/favicon.svg', ...assets.sort()];
      const version = createHash('sha256')
        .update(files.join('\n'))
        .update(readFileSync(join(out, 'index.html')))
        .digest('hex')
        .slice(0, 12);
      const path = join(out, 'sw.js');
      const source = readFileSync(path, 'utf8')
        .replace('__VERSION__', version)
        .replace('[/*__FILES__*/]', JSON.stringify(files));
      writeFileSync(path, source);
    },
  };
}

export default defineConfig({
  plugins: [shellList()],
  build: {
    // The Content-Security-Policy has no `data:`: every asset is a file.
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
  },
  server: {
    host: '127.0.0.1',
    fs: { allow: ['.', '../../docs', '../crates/honeypot-ui/assets/fonts'] },
    proxy: {
      '/api/events': { ...proxied, ws: true, rewriteWsOrigin: true },
      '/api': proxied,
      '/theme.css': proxied,
    },
  },
  test: {
    environment: 'jsdom',
    setupFiles: ['src/test/setup.ts'],
  },
});
