/**
 * Exercise a released CLI with the official TypeScript client, outside the workspace dependency
 * tree. From the repository root (Node.js 22+):
 *
 *   sdk=$(mktemp -d)
 *   npm install --prefix "$sdk" --ignore-scripts --no-save @modelcontextprotocol/client@2.5.0
 *   node scripts/mcp-smoke.mjs "$sdk" npx -y @kgdiff/cli@0.12.8
 *   node scripts/mcp-smoke.mjs "$sdk" uvx --from pykgdiff==0.12.8 kgdiff
 *   node scripts/mcp-smoke.mjs "$sdk" kgdiff
 *
 * The runner appends "mcp" to the command and starts a fresh server for each protocol.
 */
import assert from 'node:assert/strict';
import { copyFileSync, mkdtempSync, readFileSync, realpathSync, rmSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [sdk, command, ...args] = process.argv.slice(2);
assert(sdk && command, 'Usage: node scripts/mcp-smoke.mjs <sdk-dir> <command> [args...]');
const requireSdk = createRequire(resolve(sdk, 'package.json'));
const { Client } = requireSdk('@modelcontextprotocol/client');
const { StdioClientTransport } = requireSdk('@modelcontextprotocol/client/stdio');
const data = resolve(import.meta.dirname, '../examples/datasets/enterprise-kg');
const files = { before: 'before.json', after: 'after.json' };
const modern = '2026-07-28';

for (const revision of [modern, '2025-11-25']) {
  // Pin the modern revision: an automatic fallback to initialize would mask a regression.
  const client = new Client(
    { name: 'kgdiff-smoke', version: '1.0.0' },
    { versionNegotiation: { mode: revision === modern ? { pin: revision } : 'legacy' } },
  );
  const dir = realpathSync(mkdtempSync(join(tmpdir(), 'kgdiff-mcp-')));
  try {
    for (const name of Object.values(files)) copyFileSync(join(data, name), join(dir, name));
    const read = (name) => readFileSync(join(dir, name), 'utf8');
    const inline = {
      before_text: read(files.before),
      after_text: read(files.after),
      format: 'json',
    };
    await client.connect(new StdioClientTransport({ command, args: [...args, 'mcp'], cwd: dir }));
    assert.equal(client.getNegotiatedProtocolVersion(), revision);
    const server = client.getServerVersion();
    assert.equal(server.name, 'kgdiff');
    const { tools } = await client.listTools();
    assert.deepEqual(tools.map((t) => t.name).sort(), [
      'diff_graphs',
      'list_changes',
      'write_report',
    ]);

    const call = async (name, params) => {
      const result = await client.callTool({ name, arguments: params });
      assert(!result.isError, result.content[0].text);
      return result.structuredContent;
    };
    const diff = await call('diff_graphs', { ...files, hunk_limit: 1 });
    assert.deepEqual(diff.hunks, { total: 12, listed: 1, omitted: 11 });
    assert.deepEqual((await call('diff_graphs', inline)).stats, diff.stats);

    const page = { ...inline, phase: 'restructure', node: 'ENTERPRISE', limit: 1 };
    const first = await call('list_changes', page);
    assert.equal(first.total, 2);
    assert.equal(first.next_offset, 1);
    assert.equal(first.hunks[0].order, 1);
    const last = await call('list_changes', { ...page, offset: first.next_offset });
    assert.equal(last.next_offset, null);
    assert.equal(last.hunks[0].order, 3);
    const only = await call('list_changes', { ...page, kind: 'relations' });
    assert.equal(only.total, 1);
    assert.deepEqual(only.hunks, last.hunks);
    const none = await call('list_changes', { ...page, node: 'ENTER' });
    assert.equal(none.total, 0);
    assert.deepEqual(none.hunks, []);

    // A tool error must leave both the input and the session intact.
    const refused = await client.callTool({
      name: 'write_report',
      arguments: { ...files, output: files.before },
    });
    assert.equal(refused.isError, true);
    assert.match(refused.content[0].text, /is the input/);
    assert.equal(read(files.before), inline.before_text);
    const report = await call('write_report', { ...files, output: 'report.html' });
    assert.equal(report.path, join(dir, 'report.html'));
    assert(read('report.html').includes('application/kgdiff+json'));
    console.log(
      `kgdiff ${server.version}: MCP ${revision} (${client.getProtocolEra()}), all three tools passed`,
    );
  } finally {
    await client.close();
    rmSync(dir, { recursive: true, force: true });
  }
}
