import { createHash } from 'node:crypto';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  channels,
  checkFiles,
  checkSource,
  files,
  missing,
  updateNeeded,
} from '../scripts/native-release.ts';

const sha = 'a'.repeat(40);
const run = {
  path: '.github/workflows/release.yml',
  head_repository: { full_name: 'iiwish/kgdiff' },
  head_branch: 'main',
  head_sha: sha,
  event: 'push',
  status: 'completed',
  conclusion: 'success',
};

describe('native distribution', () => {
  it('requires the main Release build of this tag, not a PR, fork, check or different commit', () => {
    checkSource(run, sha, true);
    for (const change of [
      { path: '.github/workflows/ci.yml' },
      { event: 'pull_request' },
      { event: 'workflow_dispatch' },
      { head_repository: { full_name: 'other/kgdiff' } },
      { head_branch: 'other' },
      { head_sha: 'b'.repeat(40) },
      { status: 'in_progress' },
      { conclusion: 'failure' },
    ])
      expect(() => checkSource({ ...run, ...change }, sha, true)).toThrow();
    checkSource({ ...run, conclusion: 'failure' }, sha, true, true);
    expect(() => checkSource({ ...run, conclusion: 'cancelled' }, sha, true, true)).toThrow();
  });

  it('keeps the check read-only and requires a separate switch for each publisher', () => {
    const manual = 'workflow_dispatch';
    expect(channels(manual, 'check', true, true)).toEqual({ assets: false, brew: false });
    expect(channels(manual, 'assets', true, true)).toEqual({ assets: true, brew: false });
    expect(channels(manual, 'homebrew', true, true)).toEqual({ assets: false, brew: true });
    expect(channels('push', '', true, false)).toEqual({ assets: true, brew: false });
    expect(channels('push', '', true, true)).toEqual({ assets: true, brew: true });
    expect(() => channels(manual, 'assets', false, true)).toThrow();
    expect(() => channels(manual, 'homebrew', true, false)).toThrow();
    expect(() => channels(manual, 'both', true, true)).toThrow();
    expect(() => channels('pull_request', 'assets', true, true)).toThrow();
  });

  it('checks every dist checksum and Homebrew download, including the source in sha256.sum', () => {
    const dir = mkdtempSync(join(tmpdir(), 'kgdiff-assets-'));
    const write = (name: string, text: string) => writeFileSync(join(dir, name), text);
    const url = 'https://github.com/iiwish/kgdiff/releases/download/v1.2.3/';
    const sums: string[] = [];
    let formula = 'version "1.2.3"\n';
    try {
      write('global-dist-manifest.json', JSON.stringify({ announcement_tag: 'v1.2.3' }));
      for (const file of files) {
        if (file.includes('-installer.')) write(file, url);
        if (!/\.(zip|xz|gz)$/.test(file)) continue;
        write(file, file);
        const hash = createHash('sha256').update(file).digest('hex');
        const line = `${hash} *${file}`;
        sums.push(line);
        write(`${file}.sha256`, line);
        if (/darwin|linux-gnu/.test(file)) formula += `url "${url}${file}"\nsha256 "${hash}"\n`;
      }
      write('sha256.sum', sums.join('\n'));
      write('kgdiff.rb', formula);
      const hashes = checkFiles(dir, '1.2.3');
      expect(hashes.size).toEqual(19);
      expect(hashes.has('source.tar.gz')).toBe(true);
      expect(hashes.has('source.tar.gz.sha256')).toBe(true);
      expect(() => checkFiles(dir, '1.2.4')).toThrow();
      write('kgdiff.rb', formula.replace('github.com', 'untrusted.example'));
      expect(() => checkFiles(dir, '1.2.3')).toThrow(/Homebrew/);
      write('kgdiff.rb', formula);
      write('sha256.sum', sums.slice(1).join('\n'));
      expect(() => checkFiles(dir, '1.2.3')).toThrow();
      write('sha256.sum', sums.join('\n'));
      write('source.tar.gz', 'wrong bytes');
      expect(() => checkFiles(dir, '1.2.3')).toThrow();
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it('resumes a partial upload, never replacing conflicting, unfinished or immutable assets', () => {
    const hashes = new Map(files.map((name) => [name, `sha256:${name}`]));
    const assets = files.map((name) => ({ name, state: 'uploaded', digest: `sha256:${name}` }));
    const release = { assets, tag_name: 'v1.2.3', draft: false, immutable: false };
    expect(missing(release, hashes)).toEqual([]);
    const partial = { ...release, assets: assets.slice(1) };
    expect(missing(partial, hashes)).toEqual(files.slice(0, 1));
    expect(() => missing({ ...partial, immutable: true }, hashes)).toThrow();
    expect(() =>
      missing({ ...release, assets: assets.map((a) => ({ ...a, state: 'starter' })) }, hashes),
    ).toThrow();
    hashes.set('source.tar.gz', 'changed');
    expect(() => missing(release, hashes)).toThrow(/Refusing/);
  });

  it('allows a tap upgrade or identical retry, but not a downgrade or different bytes at the same version', () => {
    const current = '  version "0.12.9"';
    expect(updateNeeded(current, current, '0.12.9')).toBe(false);
    expect(updateNeeded(current, 'next', '0.12.10')).toBe(true);
    expect(() => updateNeeded(current, 'different', '0.12.9')).toThrow();
    expect(() => updateNeeded(current, 'older', '0.12.8')).toThrow();
    expect(() => updateNeeded('unknown', 'next', '0.12.10')).toThrow();
  });
});
