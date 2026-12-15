/**
 * The native distribution only consumes artifacts of release.yml. Run with Node 24,
 * without installing dependencies or running anything from a downloaded archive.
 */
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, copyFileSync, mkdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { PLATFORMS } from '../packages/cli/lib/launcher.js';

const repo = 'iiwish/kgdiff';
const api = `repos/${repo}`;
const archives = PLATFORMS.map((p) => `kgdiff-${p.target}.${p.os === 'win32' ? 'zip' : 'tar.xz'}`);
const brewArchives = archives.filter((name) => /-(apple-darwin|linux-gnu)\.tar\.xz$/.test(name));
const installers = ['kgdiff-installer.sh', 'kgdiff-installer.ps1'];
const checksummed = [...archives, 'source.tar.gz'];
export const files = [
  ...checksummed.flatMap((name) => [name, `${name}.sha256`]),
  ...installers,
  'sha256.sum',
];

interface Run {
  path: string;
  head_repository: { full_name: string };
  head_branch: string;
  head_sha: string;
  event: string;
  status: string;
  conclusion: string | null;
}
interface Asset {
  name: string;
  state: string;
  digest: string | null;
}
interface Release {
  tag_name: string;
  draft: boolean;
  immutable: boolean;
  assets: Asset[];
}

function gh(...args: string[]) {
  return execFileSync('gh', args, { encoding: 'utf8' }).trim();
}
function get<T>(path: string): T {
  return JSON.parse(gh('api', `${api}/${path}`));
}
function output(key: string, value: string | boolean) {
  console.log(`${key}=${value}`);
  const path = process.env.GITHUB_OUTPUT;
  if (path) appendFileSync(path, `${key}=${value}\n`);
}

export function checkSource(run: Run, sha: string, manual: boolean, releaseSucceeded = false) {
  assert.equal(run.path, '.github/workflows/release.yml');
  assert.equal(run.event, 'push');
  assert.equal(run.head_repository.full_name, repo);
  assert.equal(run.head_branch, 'main');
  assert.match(sha, /^[0-9a-f]{40}$/);
  assert.equal(run.head_sha, sha, 'Release tag does not point to the source run');
  if (manual) {
    assert.equal(run.status, 'completed');
    // A downstream publisher may have failed after the tag and Release were created.
    assert(
      run.conclusion === 'success' || (run.conclusion === 'failure' && releaseSucceeded),
      'Not a completed release build',
    );
  }
}

function tagSha(version: string) {
  const ref = get<{ object: { type: string; sha: string } }>(`git/ref/tags/v${version}`);
  assert.equal(ref.object.type, 'commit');
  return ref.object.sha;
}
function release(version: string) {
  assert.equal(tagSha(version), process.env.SOURCE_SHA, 'Tag changed during publication');
  const r = get<Release>(`releases/tags/v${version}`);
  assert.equal(r.tag_name, `v${version}`);
  assert(!r.draft);
  return r;
}

export function checkFiles(dir: string, version: string) {
  const read = (name: string) => readFileSync(join(dir, name), 'utf8');
  const manifest = JSON.parse(read('global-dist-manifest.json'));
  assert.equal(manifest.announcement_tag, `v${version}`);
  const sums = read('sha256.sum').trim().split(/\r?\n/);
  assert.equal(sums.length, checksummed.length);
  const hashes = new Map<string, string>();
  for (const name of files) {
    const data = readFileSync(join(dir, name));
    assert(data.length, `Empty ${name}`);
    const hash = createHash('sha256').update(data).digest('hex');
    hashes.set(name, `sha256:${hash}`);
  }
  for (const name of checksummed) {
    const line = `${hashes.get(name)?.slice(7)} *${name}`;
    assert.equal(read(`${name}.sha256`).trim(), line);
    assert(sums.includes(line), `Wrong or missing ${name} in sha256.sum`);
  }
  const base = `https://github.com/${repo}/releases/download/v${version}/`;
  for (const name of installers)
    assert(read(name).includes(base.slice(0, -1)), `Wrong version in ${name}`);
  const formula = read('kgdiff.rb');
  assert(formula.includes(`version "${version}"`));
  const urls = [...formula.matchAll(/^\s*url "([^"]+)"\s+sha256 "([a-f0-9]{64})"/gm)];
  assert.equal(urls.length, brewArchives.length);
  for (const name of brewArchives) {
    assert(
      urls.some(([, url, hash]) => url === base + name && `sha256:${hash}` === hashes.get(name)),
      `Unexpected Homebrew URL or digest for ${name}`,
    );
  }
  return hashes;
}

export function missing(r: Release, hashes: Map<string, string>, names = files) {
  const missing: string[] = [];
  for (const name of names) {
    const asset = r.assets.find((a) => a.name === name);
    if (!asset) missing.push(name);
    else {
      assert.equal(asset.state, 'uploaded', name);
      assert.equal(asset.digest, hashes.get(name), `Refusing to replace ${name}`);
    }
  }
  assert(!r.immutable || !missing.length, 'Immutable release is missing assets');
  return missing;
}

export function channels(event: string, channel: string, enabled: boolean, brewEnabled: boolean) {
  if (event === 'push') return { assets: enabled, brew: brewEnabled };
  assert.equal(event, 'workflow_dispatch');
  assert(['check', 'assets', 'homebrew'].includes(channel), 'Unknown distribution channel');
  if (channel === 'assets') assert(enabled, 'NATIVE_RELEASE_ENABLED is off');
  if (channel === 'homebrew') assert(brewEnabled, 'HOMEBREW_RELEASE_ENABLED is off');
  return { assets: channel === 'assets', brew: channel === 'homebrew' };
}

export function updateNeeded(current: string, next: string, version: string) {
  if (current === next) return false;
  const previous = current.match(/^\s*version "(\d+\.\d+\.\d+)"$/m)?.[1];
  assert(
    previous && previous.localeCompare(version, 'en', { numeric: true }) < 0,
    'Refusing to replace a conflicting or newer formula',
  );
  return true;
}

async function tap(version: string) {
  assert(process.env.GH_TOKEN, 'Missing HOMEBREW_TAP_TOKEN in the homebrew environment');
  const url = 'https://api.github.com/repos/iiwish/homebrew-tap/contents/Formula/kgdiff.rb';
  const headers = {
    Authorization: `Bearer ${process.env.GH_TOKEN}`,
    Accept: 'application/vnd.github+json',
  };
  const formula = readFileSync('verified/kgdiff.rb', 'utf8');
  const existing = await fetch(`${url}?ref=main`, { headers });
  let sha: string | undefined;
  if (existing.ok) {
    const file = (await existing.json()) as { content: string; sha: string };
    if (!updateNeeded(Buffer.from(file.content, 'base64').toString(), formula, version)) {
      console.log('Formula is current');
      return;
    }
    sha = file.sha;
  } else assert.equal(existing.status, 404);
  // Contents API uses the old blob SHA as a compare-and-swap. Never force a tap update.
  const result = await fetch(url, {
    method: 'PUT',
    headers,
    body: JSON.stringify({
      message: `kgdiff ${version}`,
      branch: 'main',
      sha,
      content: Buffer.from(formula).toString('base64'),
    }),
  });
  assert(result.ok, `Tap update failed: HTTP ${result.status}`);
  console.log(`Updated Formula/kgdiff.rb to ${version}`);
}

async function main() {
  const [command, dir] = process.argv.slice(2);
  if (command === 'check') {
    const { version } = JSON.parse(readFileSync('packages/cli/package.json', 'utf8'));
    checkFiles(dir ?? 'dist', version);
    return;
  }
  const { VERSION: version = '', SOURCE_RUN: id = '', GITHUB_EVENT_NAME: event = '' } = process.env;
  assert.match(version, /^\d+\.\d+\.\d+$/);
  assert.equal(process.env.GITHUB_REPOSITORY, repo);
  assert.equal(process.env.GITHUB_REF, 'refs/heads/main');
  if (command === 'source') {
    assert.match(id, /^[1-9]\d*$/);
    const run = get<Run>(`actions/runs/${id}`);
    const sha = tagSha(version);
    if (event === 'push') {
      assert.equal(id, process.env.GITHUB_RUN_ID);
      assert.equal(sha, process.env.GITHUB_SHA);
    } else assert.equal(event, 'workflow_dispatch');
    const succeeded =
      run.conclusion === 'failure' &&
      get<{ jobs: { name: string; conclusion: string }[] }>(
        `actions/runs/${id}/jobs?per_page=100`,
      ).jobs.some((j) => j.name === 'Version or publish' && j.conclusion === 'success');
    checkSource(run, sha, event === 'workflow_dispatch', succeeded);
    output('source', sha);
    return;
  }
  if (command === 'tap') return tap(version);
  const r = release(version);
  const hashes = checkFiles(command === 'plan' ? 'dist' : 'verified', version);
  if (command === 'verify-brew') {
    assert.equal(
      get<Release>('releases/latest').tag_name,
      r.tag_name,
      'Only the latest release may update the tap',
    );
    assert.deepEqual(missing(r, hashes, brewArchives), [], 'Missing Homebrew downloads');
    return;
  }
  const pending = missing(r, hashes);
  console.log(
    `${files.length - pending.length}/${files.length} matching assets; missing: ${pending.join(', ')}`,
  );
  if (command === 'upload') {
    if (pending.length)
      gh(
        'release',
        'upload',
        `v${version}`,
        '--repo',
        repo,
        ...pending.map((name) => join('verified', name)),
      );
    assert.deepEqual(missing(release(version), hashes), [], 'Release upload incomplete');
    return;
  }
  assert.equal(command, 'plan');
  const { CHANNEL, ENABLE_ASSETS, ENABLE_BREW } = process.env;
  const plan = channels(event, CHANNEL ?? '', ENABLE_ASSETS === 'true', ENABLE_BREW === 'true');
  const assets = plan.assets && pending.length > 0;
  if (plan.brew && !assets)
    assert.deepEqual(missing(r, hashes, brewArchives), [], 'Publish GitHub downloads first');
  if (assets || plan.brew) {
    mkdirSync('verified');
    for (const name of [...files, 'kgdiff.rb', 'global-dist-manifest.json'])
      copyFileSync(join('dist', name), join('verified', name));
  }
  output('assets', assets);
  output('brew', plan.brew);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
