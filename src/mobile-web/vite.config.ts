import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Plugin } from 'vite';
import { defineConfig } from 'vitest/config';

/** The demo gateway, or the one named by `HP_GATEWAY`. It accepts its own address only. */
const gateway = process.env['HP_GATEWAY'] ?? 'http://127.0.0.1:7431';
const proxied = { target: gateway, changeOrigin: true, headers: { origin: gateway } };

/**
 * Gives the service worker the files of the shell, and a cache name that follows them. A script the
 * page only loads when it needs it (the diagrams) stays out: every phone would fetch it for nothing.
 */
function shellList(): Plugin {
  let out = 'dist';
  let built: string[] = [];
  return {
    name: 'hp-shell-list',
    apply: 'build',
    configResolved(config) {
      out = config.build.outDir;
    },
    generateBundle(_options, bundle) {
      const needed = new Set<string>();
      const need = (name: string) => {
        const file = bundle[name];
        if (needed.has(name) || file?.type !== 'chunk') return;
        needed.add(name);
        file.imports.forEach(need);
      };
      for (const file of Object.values(bundle)) if (file.type === 'chunk' && file.isEntry) need(file.fileName);
      built = Object.values(bundle)
        .filter((file) => file.fileName.startsWith('assets/') && (file.type === 'asset' || needed.has(file.fileName)))
        .map((file) => `/${file.fileName}`);
    },
    closeBundle() {
      const files = ['/', '/look.js', '/theme.css', '/manifest.webmanifest', '/favicon.svg', ...built.sort()];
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
