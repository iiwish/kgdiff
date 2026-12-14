import { defineProject } from 'vitest/config';
import { alias } from '../../vitest.shared.ts';

export default defineProject({
  resolve: {
    alias,
    // The Svelte recipe needs the browser exports for both mount and DOM initialization.
    conditions: ['browser'],
  },
  test: {
    name: 'viewer',
    environment: 'happy-dom',
    // kgdiff's WebAssembly modules, read from disk (happy-dom cannot fetch them).
    setupFiles: ['../compute/test/setup-dom.ts'],
    include: ['test/**/*.test.{ts,tsx}'],
    // One copy of Svelte's runtime for the compiled component and `mount`.
    server: { deps: { inline: [/[\\/]svelte[\\/]/] } },
  },
});
