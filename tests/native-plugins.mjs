// Opt-in: run installed CLIs only against the tracked, skills-only fixture.
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { cp, mkdir, mkdtemp, readFile, realpath, rename, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';

const root = await realpath(await mkdtemp(join(tmpdir(), 'desk-plugins-')));
const market = join(root, 'shared market');
const fixture = resolve('target/debug/examples/fixture_host');
const selector = 'notes@desk-local';

async function checkCodex(options) {
  const child = spawn('codex', ['app-server', '--listen', 'stdio://'], {
    ...options, stdio: ['pipe', 'pipe', 'ignore'], timeout: 20000,
  });
  const output = createInterface({input: child.stdout})[Symbol.asyncIterator]();
  async function rpc(method, params, id) {
    child.stdin.write(JSON.stringify({method, params, id}) + '\n');
    if (!id) return;
    for (;;) {
      const line = await output.next();
      assert.ok(!line.done, `Codex exited during ${method}`);
      const reply = JSON.parse(line.value);
      if (reply.id !== id) continue;
      assert.ok(reply.result, `Codex rejected ${method}`);
      return reply.result;
    }
  }
  try {
    await rpc('initialize', {clientInfo:{name:'agentdesk',version:'1.0.0'},capabilities:{experimentalApi:true}}, 1);
    await rpc('initialized', {});
    const list = await rpc('plugin/list', {cwds:[market],marketplaceKinds:['local'],forceRefetch:false}, 2);
    const catalog = list.marketplaces.find(item => item.name === 'desk-local');
    const {plugin} = await rpc('plugin/read', {marketplacePath:catalog.path,pluginName:'notes'}, 3);
    assert.ok(plugin.summary.installed && plugin.summary.enabled);
    assert.ok(plugin.skills.some(skill => skill.name === 'notes:inspect' && skill.enabled));
  } finally {
    if (child.exitCode === null && child.signalCode === null) {
      child.kill();
      await once(child, 'exit');
    }
  }
}

try {
  await cp('tests/fixtures/shared-market', market, {recursive:true});
  for (const cli of ['codex','claude']) {
    const home = join(root, cli);
    const env = {
      PATH: process.env.PATH, HOME:home, CODEX_HOME:join(home,'codex'), CLAUDE_CONFIG_DIR:join(home,'claude'),
      XDG_CONFIG_HOME:join(home,'config'), XDG_CACHE_HOME:join(home,'cache'),
      DISABLE_AUTOUPDATER:'1', CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC:'1',
      HTTP_PROXY:'http://127.0.0.1:1', HTTPS_PROXY:'http://127.0.0.1:1',
    };
    await mkdir(env.CODEX_HOME, {recursive:true});
    const options = {cwd:market,env,encoding:'utf8',timeout:20000};
    const plugin = (...args) => execFileSync(cli, ['plugin', ...args], options);
    if (cli === 'claude') {
      const catalog = join(market,'.claude-plugin');
      const alternative = join(market,'.agents','plugins');
      await mkdir(join(market,'.agents'));
      await rename(catalog,alternative);
      const result = spawnSync(cli,['plugin','marketplace','add','./','--json'],options);
      assert.equal(result.status,1);
      assert.equal(JSON.parse(result.stdout).failureCode,'manifest_missing');
      await rename(alternative,catalog);
    }
    plugin('marketplace','add','./','--json');
    plugin(cli === 'codex' ? 'add' : 'install', selector, '--json');
    const document = plugin('list','--json');
    const index = await readFile(join(market,'.claude-plugin','marketplace.json'),'utf8');
    const state = cli === 'codex' ? 'ready' : 'claude_manifest';
    const input = [{state:'marketplace_directory',root:market},{state,document:index},{state,document}]
      .map(input => JSON.stringify({kind:'import_plugin_inventory',input})+'\n').join('');
    const [,shared,catalog,installed] = execFileSync(fixture,[join(home,'desk'),'en'],{...options,input})
      .trim().split('\n').map(line => JSON.parse(line).Ok?.plugins);
    assert.equal(shared.state,'shared_marketplace');
    assert.equal(catalog.name,'desk-local');
    assert.equal(installed.state,cli === 'codex' ? 'ready' : 'claude_installed');
    const row = installed.entries.find(item => item.id === selector);
    assert.ok(row.enabled);
    assert.equal(row.version,shared.entries[0].version);
    assert.ok(!JSON.stringify(installed).includes(root));
    if (cli === 'codex') {
      assert.ok(row.installed);
      await checkCodex(options);
    } else {
      assert.match(plugin('details',selector), /Skills \(1\)\s+inspect\b/);
    }
    console.log(`${cli}: installed one shared package, discovered its skill and imported the installation.`);
  }
} finally {
  await rm(root, {recursive:true,force:true});
}
