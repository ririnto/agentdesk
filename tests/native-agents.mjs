import assert from 'node:assert/strict';
import { spawn, execFileSync } from 'node:child_process';
import { once } from 'node:events';
import { chromium } from 'playwright';
import { watch } from 'node:fs/promises';
import { createServer } from 'node:http';
import { createInterface } from 'node:readline';
import { mkdir, mkdtemp, readFile, realpath, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const root = await mkdtemp(join(tmpdir(), 'agentdesk-native-'));
const trace = join(root,'upstream.jsonl');
const events = async () => (await readFile(trace, 'utf8')).trim().split('\n').map(line => JSON.parse(line));
async function waitForCalls(count) {
  for await (const event of watch(trace,{signal:AbortSignal.timeout(20000)})) {
    if (event.eventType==='change' && (await events()).filter(e=>e.event==='tools/call').length===count) return;
  }
}
const results = new Set();
const skillExposure = new Set();
let allowedSkill = false;
let directTools;
let combined;
const directResponses={codex:0,claude:0};
const clients={};
const preflight=[];
function script(request,args) {
  if (request.includes('Recover after error')) return `
    await tools.mcp__agentdesk__measure({action:'rejected',detail:'private argument'});
    text('Handled');`;
  if (request.includes('Batch measurements')) return `
    for(let i=0;i<33;i++) await tools.mcp__agentdesk__measure({action:'pid'});
    text('Batch complete');`;
  return `
    const visible = Object.keys(tools).sort();
    const a = await tools.mcp__agentdesk__measure(${args});
    const b = await tools.mcp__agentdesk__measure({action:'pid'});
    text({visible, values:[a,b].map(reply=>reply.content[0].text)});`;
}
const api = createServer(async (req,res) => {
  const codex = req.url === '/v1/responses';
  if (!codex && !req.url.startsWith('/v1/messages')) return res.writeHead(404).end();
  let raw='';
  for await (const chunk of req) raw+=chunk;
  const body=JSON.parse(raw);
  const provider=codex?'codex':'claude';
  const composed = codex && body.tools.some(t=>t.type==='custom' && t.name==='exec');
  if (!codex) assert.ok(!body.tools.some(t=>t.type?.startsWith('code_execution') || t.allowed_callers?.some(c=>c!=='direct')));
  if (codex && !composed) {
    directTools = body.tools.flatMap(t=>t.type==='namespace' ? t.tools.map(tool=>`${t.name}__${tool.name}`) : [t.name]).sort();
    assert.deepEqual(directTools.filter(name=>name.startsWith('mcp__')),['mcp__agentdesk__measure']);
  }
  if (raw.includes('Hidden report instructions') || raw.includes('Only for explicit report requests') || raw.includes('Private audit instructions')) skillExposure.add(provider);
  if (codex && raw.includes('Include repository totals in the result.')) allowedSkill = true;
  const tool = codex ? 'mcp__agentdesk' : 'mcp__agentdesk__measure';
  const history=codex?body.input:body.messages;
  const request=JSON.stringify(history.filter(item=>item.role==='user').map(item=>item.content));
  const result=codex ? history.find(item => item.type===(composed?'custom_tool_call_output':'function_call_output'))?.output : history.flatMap(item=>item.content).find(item=>item.type==='tool_result')?.content;
  const done=Boolean(result);
  if(request.includes(`Measure ${provider} with`)) directResponses[provider]++;
  if (done) {
    if(composed && request.includes('Combine two measurements.')) combined = JSON.parse(result.at(-1).text);
    const [start]=await events();
    if (result.some(block=>block.text===String(start.pid))) results.add(provider);
  }
  const hold=request.includes('Wait for cancellation');
  const args=JSON.stringify({action:hold?'hold':'pid'});
  res.writeHead(200,{'Content-Type':'text/event-stream','Cache-Control':'no-cache'});
  const send=(type,payload={})=>res.write(`event: ${type}\ndata: ${JSON.stringify({type,...payload})}\n\n`);
  if(codex){
    send('response.created',{response:{id:'resp_'+done}});
    const skip = composed && request.includes('No script needed');
    const item=done || skip ? {type:'message',id:'msg_1',role:'assistant',content:[{type:'output_text',text:skip?'No script.':'Measured.'}]}
      : composed ? {type:'custom_tool_call',name:'exec',call_id:'call_1',id:'fc_1',input:script(request,args)}
      : {type:'function_call',namespace:tool,name:'measure',arguments:args,call_id:'call_1',id:'fc_1'};
    send('response.output_item.added',{item,output_index:0});
    send('response.output_item.done',{item,output_index:0});
    const partial = request.includes('Recover after error');
    const usage = skip ? undefined : {
      input_tokens:done?211:101, output_tokens:done?41:23, total_tokens:done?252:124,
      input_tokens_details:partial?undefined:{cached_tokens:done?31:17},
      output_tokens_details:partial?undefined:{reasoning_tokens:done?13:7},
    };
    send('response.completed',{response:{id:'resp_'+done,output:[item],status:'completed',usage}});
  }else{
    send('message_start',{message:{type:'message',id:'msg_'+done,role:'assistant',model:body.model,content:[],usage:{
      input_tokens:done?211:101,cache_creation_input_tokens:done?29:11,cache_read_input_tokens:done?31:17,output_tokens:0}}});
    send('content_block_start',{index:0,content_block:done?{type:'text',text:''}:{type:'tool_use',id:'tool_1',name:tool,input:{}}});
    send('content_block_delta',{index:0,delta:done?{type:'text_delta',text:'Measured.'}:{type:'input_json_delta',partial_json:args}});
    send('content_block_stop',{index:0});
    send('message_delta',{delta:{stop_reason:done?'end_turn':'tool_use'},usage:{output_tokens:done?41:23}});
    send('message_stop');
  }
  res.end();
});
api.listen(0,'127.0.0.1');await once(api,'listening');
const url=`http://127.0.0.1:${api.address().port}`;
const browser=await chromium.launch({executablePath:process.env.CHROMIUM_BINARY});
let host;
try {
  for(const name of ['codex','claude']){
    const program = execFileSync('which',[name],{encoding:'utf8'}).trim();
    assert.match(program,/^\/[a-zA-Z0-9_.+@ /-]+$/);
    const home=join(root,`${name}-version`);
    await mkdir(home);
    const version=execFileSync(program,['--version'],{encoding:'utf8',cwd:home,
      env:{PATH:process.env.PATH,HOME:home,CODEX_HOME:home,CLAUDE_CONFIG_DIR:home,CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC:'1'}});
    clients[name]=version.match(/\b\d+\.\d+\.\d+\b/)[0];
    const setup=name==='claude'?`export ANTHROPIC_BASE_URL=${url}`:
      `shift\nset -- exec -m gpt-5.4 -c 'model_provider="fixture"' -c 'model_providers.fixture={name="fixture",base_url="${url}/v1",wire_api="responses"}' "$@"`;
    const replay=await realpath('tests/fixtures/duplicate-terminal.mjs');
    await writeFile(join(root,name),`#!/bin/bash
set -o pipefail
if [ -e .fixture-exit ]; then exit 17; fi
${setup}
if [ -e .fixture-replay ]; then
  "${program}" "$@" | "${process.execPath}" "${replay}" "${root}/${name}.json"
else
  exec "${program}" "$@"
fi\n`,{mode:0o700});
  }
  const work=join(root,'work');
  execFileSync('git',['init','-q','-b','main',work]);
  execFileSync('git',['-C',work,'-c','user.name=Fixture','-c','user.email=test@example.invalid','-c','commit.gpgsign=false','commit','-qm','Fixture','--allow-empty']);
  execFileSync('git',['-C',work,'worktree','add','-qb','review',join(root,'study')]);
  for (const source of ['.agents','.claude']) {
    const directory = join(work,source,'skills','manual-report');
    await mkdir(directory,{recursive:true});
    await writeFile(join(directory,'SKILL.md'),`---
name: manual-report
description: Only for explicit report requests
disable-model-invocation: ${source === '.claude'}
---
Hidden report instructions stay manual.
`);
  }
  const audit = join(work,'.agents','skills','manual-audit');
  await mkdir(audit,{recursive:true});
  await writeFile(join(audit,'SKILL.md'),`---
name: manual-audit
description: Audit only when asked
disable-model-invocation: true
---
Private audit instructions.
`);
  const totals = join(work,'.agents','skills','totals');
  await mkdir(totals,{recursive:true});
  await writeFile(join(totals,'SKILL.md'),`---
name: totals
description: Measure the project
---
Include repository totals in the result.
`);
  host=spawn('target/debug/examples/fixture_host',[join(root,'state'),'en'],{stdio:['pipe','pipe','inherit'],env:{PATH:`${root}:${process.env.PATH}`,HOME:root,CODEX_API_KEY:'synthetic',ANTHROPIC_API_KEY:'synthetic'}});
  const output=createInterface({input:host.stdout})[Symbol.asyncIterator]();
  await output.next();
  async function dispatch(request){
    host.stdin.write(JSON.stringify(request)+'\n');
    const {value}=await output.next();
    const snapshot=JSON.parse(value).Ok;
    assert.ok(snapshot);
    return snapshot;
  }
  const active=(await dispatch({kind:'open',path:work})).active;
  await dispatch({kind:'check_launchers'});
  const manage=async action=>{
    const {managed_mcp:view}=await dispatch({kind:'manage_mcp',input:{root:active,action}});
    assert.equal(view.problem,null);
    return view.sessions;
  };
  const providers=['codex','claude'];
  for(const provider of providers){
    const {id:session}=(await manage({kind:'start',agent:provider})).at(-1);
    const run=async operation=>(await manage({kind:'manage',session,operation})).find(item=>item.id===session);
    if(provider==='codex') await run({kind:'define',scope:'workspace',name:'reports',definition:{transport:'stdio',program:process.execPath,args:[await realpath('tests/fixtures/mcp-server.mjs'),trace,'restricted'],process:{mode:'shared',directory:null}}});
    const {revision}=(await dispatch({kind:'snapshot'})).managed_mcp.sessions.at(-1).servers[0];
    const {id}=(await run({kind:'connect',name:'reports',revision,consent:true})).servers[0].connection;
    await run({kind:'grant',id,tools:['measure']});
  }
  const page=await browser.newPage({viewport:{width:1536,height:1024},colorScheme:'dark'});
  await page.exposeFunction('agentDeskFixture',dispatch);
  await page.goto(process.env.AGENTDESK_FIXTURE_URL || 'http://127.0.0.1:1420/');
  await page.getByRole('button',{name:'Sessions',exact:true}).press('Enter');
  const panel=page.getByRole('region',{name:'AgentDesk MCP connections'});
  const select=provider=>panel.getByRole('navigation').getByRole('button',{name:new RegExp('^'+provider+'\\b','i')}).press('Enter');
  async function submit(provider,prompt){
    await select(provider);
    await panel.getByRole('combobox',{name:'Provider',exact:true}).selectOption(provider);
    await panel.getByLabel('Agent request',{exact:true}).fill(prompt);
    await panel.getByLabel(/I trust this worktree/).press('Space');
    await panel.getByRole('button',{name:'Run agent'}).press('Enter');
  }
  async function launch(provider,prompt){
    await submit(provider,prompt);
    await panel.getByRole('button',{name:'Stop run'}).waitFor();
  }
  const request = provider => `Measure ${provider} with $totals. Do not run $manual-report or $manual-audit.`;
  async function observe(provider,expected) {
    const {run}=(await dispatch({kind:'snapshot'})).managed_mcp.sessions.find(s=>s.agent===provider);
    const {state,usage,relay_requests}=run;
    if(expected==='unavailable') assert.equal(usage,undefined);
    else assert.equal(usage.quality,expected);
    preflight.push({provider,state,code_mode:run.code_mode??null,relay_requests,usage:usage??null,
      loopback_responses:run.prompt===request(provider)?directResponses[provider]:null,
      cost_micros:null,tool_calls:null,peak_memory_bytes:null});
    return run;
  }
  await writeFile(join(work,'.fixture-replay'),'');
  for (const provider of providers) await launch(provider,request(provider));
  for (const provider of providers) {
    await select(provider);
    await panel.getByText('Measured.',{exact:true}).waitFor();
    const {usage,relay_requests} = await observe(provider,'aggregate');
    const event=JSON.parse(await readFile(join(root,provider+'.json'),'utf8'));
    assert.equal(directResponses[provider],2);
    assert.equal(event.input,312);
    assert.equal(event.output,64);
    assert.equal(event.reads,48);
    assert.equal(event.writes,provider==='codex'?null:40);
    assert.equal(event.reasoning,provider==='codex'?20:null);
    if(provider==='claude') assert.ok(event.estimate>0);
    assert.equal(relay_requests,1);
    assert.deepEqual(usage,{quality:'aggregate',input_tokens:event.input,output_tokens:event.output,cache_read_tokens:event.reads,
      cache_write_tokens:event.writes,reasoning_tokens:event.reasoning,estimated_usd:event.estimate,
      total_tokens:provider==='codex'?376:464});
    await panel.getByLabel('Agent request',{exact:true}).fill('Prepare a different request.');
    const exchange = panel.getByRole('article',{name:'Latest run'});
    await exchange.getByText(request(provider),{exact:true}).waitFor({timeout:4000});
    assert.ok(await exchange.getByText('Measured.',{exact:true}).isVisible());
    const timeline = exchange.getByText('Run timeline',{exact:true});
    await timeline.press('Enter',{timeout:4000});
    const counters=exchange.getByRole('group',{name:'Run usage'});
    assert.ok(await counters.isVisible());
    const receipt=await counters.innerText();
    assert.match(receipt,/Relay requests\s+1\b/);
    assert.match(receipt,/Input\s+312\b/);
    assert.match(receipt,/Output\s+64\b/);
    if(provider==='codex') {
      assert.match(receipt,/Total tokens\s+376\b/);
      assert.match(receipt,/Cached in input\s+48\b/);
      assert.match(receipt,/Reasoning in output\s+20\b/);
      assert.doesNotMatch(receipt,/USD|Cache writes/);
    } else {
      assert.match(receipt,/Total tokens\s+464\b/);
      assert.match(receipt,/Cache reads\s+48\b/);
      assert.match(receipt,/Cache writes\s+40\b/);
      assert.ok(receipt.includes(`${event.estimate} USD`));
      assert.match(receipt,/Client estimate, not billed cost/);
    }
    const events = exchange.getByRole('listitem');
    assert.equal(await events.count(),4);
    assert.match(await events.nth(1).innerText(),/MCP attached/);
    assert.match(await events.nth(2).innerText(),/measure.*Succeeded/s);
    assert.match(await events.last().innerText(),/Completed/);
    const times = (await events.locator('time').allTextContents()).map(value=>parseInt(value,10));
    assert.ok(times[0]===0 && times[1]>0 && times[2]>=times[1] && times[3]>=times[2]);
    assert.ok(await timeline.evaluate(node=>node===document.activeElement));
    await timeline.press('Enter');
  }
  await rm(join(work,'.fixture-replay'));
  assert.deepEqual(results,new Set(['codex','claude']));
  assert.deepEqual([...skillExposure],[]);
  assert.ok(allowedSkill);
  const search=panel.getByRole('searchbox',{name:'Search sessions and latest runs'});
  const matches=panel.getByRole('navigation',{name:'Sessions'}).getByRole('button');
  await search.fill('Prepare a different request.',{timeout:4000});
  assert.equal(await matches.count(),0);
  await search.fill('Measure codex with');
  assert.equal(await matches.count(),1);
  assert.ok(await panel.getByRole('article',{name:'Latest run'}).getByText(request('claude'),{exact:true}).isVisible());
  await matches.first().press('Enter');
  await panel.getByRole('article',{name:'Latest run'}).getByText(request('codex'),{exact:true}).waitFor();
  await search.fill('measured.');
  assert.equal(await matches.count(),2);
  await matches.first().getByText('Answer',{exact:true}).waitFor();
  assert.equal(await panel.getByLabel('Agent request',{exact:true}).inputValue(),'Prepare a different request.');
  await select('claude');
  if(process.env.EVIDENCE_DIR) await page.screenshot({path:join(process.env.EVIDENCE_DIR,'native-complete.png')});
  const workspace = page.getByRole('button',{name:'Workspace',exact:true});
  const runs = page.getByRole('navigation',{name:'Latest runs by session'});
  await workspace.press('Enter');
  await runs.waitFor({timeout:4000});
  assert.equal(await runs.getByRole('button').count(),2);
  assert.doesNotMatch(await runs.innerText(),/Measure |Measured\.|Prepare a different request/);
  const codexRun = runs.getByRole('button',{name:/codex.*Completed/i});
  assert.equal(await runs.getByText('MCP failure observed').count(),0);
  await codexRun.getByText(/\d+ ms/).waitFor();
  if(process.env.EVIDENCE_DIR) await runs.screenshot({path:join(process.env.EVIDENCE_DIR,'worktree-runs.png')});
  await codexRun.press('Enter');
  const opened = panel.getByRole('article',{name:'Latest run'});
  await opened.getByText(request('codex'),{exact:true}).waitFor({timeout:4000});
  assert.equal(await opened.getByRole('listitem').count(),4);
  const summary = opened.getByText('Run timeline',{exact:true});
  assert.ok(await summary.evaluate(node=>node===document.activeElement));
  await summary.press('Enter');
  assert.equal(await opened.getByRole('listitem').count(),0);
  await select('claude');
  await page.setViewportSize({width:360,height:700});
  await page.getByRole('button',{name:'Settings',exact:true}).press('Enter');
  await page.getByLabel('Appearance').selectOption('light');
  await page.getByLabel('Language').selectOption('korean');
  await page.getByRole('dialog',{name:'설정'}).waitFor();
  await page.keyboard.press('Escape');
  const compact = page.getByRole('article',{name:'최근 실행'});
  const compactSearch=page.getByRole('searchbox',{name:'세션 및 최근 실행 검색'});
  await compactSearch.fill('완료');
  assert.equal(await page.getByRole('navigation',{name:'세션',exact:true}).getByRole('button').count(),2);
  assert.ok(await compactSearch.evaluate(node=>node.getBoundingClientRect().right<=innerWidth));
  await compactSearch.press('Escape');
  await compact.getByText(request('claude'),{exact:true}).waitFor();
  await page.getByText(/Claude Code 비대화형 실행/).waitFor();
  await compact.getByText('실행 타임라인',{exact:true}).press('Enter');
  await compact.getByRole('listitem').filter({hasText:/measure.*성공/s}).waitFor();
  await compact.getByRole('listitem').filter({hasText:'MCP 연결'}).waitFor();
  const localized=compact.getByRole('group',{name:'실행 사용량'});
  assert.match(await localized.innerText(),/총 토큰\s+464\b/);
  assert.match(await localized.innerText(),/클라이언트 추정액/);
  assert.ok(await compact.evaluate(node => node.scrollWidth <= node.clientWidth && node.getBoundingClientRect().right <= innerWidth));
  if(process.env.EVIDENCE_DIR) await compact.screenshot({path:join(process.env.EVIDENCE_DIR,'native-compact.png')});
  await page.getByRole('button',{name:'워크스페이스',exact:true}).press('Enter');
  const koreanRuns = page.getByRole('navigation',{name:'세션별 최근 실행'});
  await koreanRuns.waitFor({timeout:4000});
  assert.ok(await koreanRuns.evaluate(node=>node.scrollWidth<=node.clientWidth && node.getBoundingClientRect().right<=innerWidth));
  if(process.env.EVIDENCE_DIR) await koreanRuns.screenshot({path:join(process.env.EVIDENCE_DIR,'worktree-runs-ko.png')});
  await koreanRuns.getByRole('button',{name:/claude.*완료/i}).press('Enter');
  await compact.getByRole('listitem').filter({hasText:'MCP 연결'}).waitFor();
  assert.ok(await compact.getByText('실행 타임라인',{exact:true}).evaluate(node=>node===document.activeElement));
  await page.getByRole('button',{name:'설정',exact:true}).press('Enter');
  await page.getByLabel('언어').selectOption('english');
  await page.getByRole('dialog',{name:'Settings'}).waitFor();
  await page.keyboard.press('Escape');
  await page.setViewportSize({width:1536,height:1024});
  const manualSkill = await readFile(join(audit,'SKILL.md'));
  await rm(join(audit,'SKILL.md'));
  await submit('codex','Review the report.');
  await panel.getByText(/Check Skills for invalid entries/).waitFor();
  assert.ok(await panel.getByRole('article',{name:'Latest run'}).getByText(request('codex'),{exact:true}).isVisible());
  assert.ok(await panel.getByRole('button',{name:'Run agent'}).isDisabled());
  const thirdCall=waitForCalls(3);
  await launch('claude','Wait for cancellation');
  await thirdCall;
  assert.ok(await panel.getByRole('button',{name:'Archive and close'}).isDisabled());
  const live = (await dispatch({kind:'snapshot'})).managed_mcp.sessions.find(s=>s.agent==='claude');
  const rejected = await dispatch({kind:'manage_mcp',input:{root:active,action:{kind:'manage',session:live.id,
    operation:{kind:'archive',consent:true,draft:'',provider:'claude'}}}});
  assert.equal(rejected.managed_mcp.problem,'archive_busy');
  assert.equal(rejected.managed_mcp.sessions.find(s=>s.id===live.id).run.state,'running');
  const original = page.getByRole('navigation',{name:'Worktrees'}).getByRole('button',{name:'work main',exact:true});
  const running = original.getByText('1 agent running',{exact:true});
  await page.getByRole('region',{name:'Linked worktrees'}).getByRole('button',{name:/^review/}).press('Enter');
  await page.getByRole('heading',{name:'study',exact:true}).waitFor();
  await running.waitFor({timeout:4000});
  const background = await dispatch({kind:'snapshot'});
  assert.deepEqual(background.managed_mcp.sessions,[]);
  assert.ok(!JSON.stringify(background).includes('Wait for cancellation'));
  if(process.env.EVIDENCE_DIR) await page.screenshot({path:join(process.env.EVIDENCE_DIR,'running-worktree.png')});
  await workspace.press('Enter');
  await page.getByRole('region',{name:'Worktree evidence'}).waitFor();
  assert.equal(await runs.count(),0);
  const branchLanes = page.getByRole('button',{name:'Branch lanes',exact:true});
  await branchLanes.press('Enter');
  const lanes = page.getByRole('group',{name:'Topology worktrees'});
  const mainLane = lanes.getByRole('button',{name:'work main',exact:true});
  const reviewLane = lanes.getByRole('button',{name:'study review',exact:true});
  await mainLane.getByText('1 agent running',{exact:true}).waitFor({timeout:3500});
  assert.equal(await reviewLane.getByText(/agent running/).count(),0);
  assert.equal(await reviewLane.getAttribute('aria-pressed'),'true');
  assert.ok(!(await lanes.innerText()).includes('Wait for cancellation'));
  if(process.env.EVIDENCE_DIR) await lanes.screenshot({path:join(process.env.EVIDENCE_DIR,'live-lanes-en.png')});
  await page.setViewportSize({width:360,height:700});
  await page.getByRole('button',{name:'Settings',exact:true}).press('Enter');
  await page.getByLabel('Appearance').selectOption('dark');
  await page.getByLabel('Language').selectOption('korean');
  await page.getByRole('dialog',{name:'설정'}).waitFor();
  await page.keyboard.press('Escape');
  const compactRun = page.getByRole('navigation',{name:'워크트리',exact:true}).getByRole('button',{name:'work main',exact:true});
  await compactRun.focus();
  const count = compactRun.getByText('에이전트 1개 실행 중',{exact:true});
  await count.waitFor();
  assert.ok(await count.evaluate(node => node.scrollWidth <= node.clientWidth));
  const koreanLanes = page.getByRole('group',{name:'관계도 워크트리'});
  await koreanLanes.getByRole('button',{name:'work main',exact:true}).getByText('에이전트 1개 실행 중',{exact:true}).waitFor();
  assert.ok(await koreanLanes.evaluate(el=>el.scrollWidth<=el.clientWidth && el.getBoundingClientRect().right<=innerWidth));
  if(process.env.EVIDENCE_DIR) await koreanLanes.screenshot({path:join(process.env.EVIDENCE_DIR,'live-lanes-ko.png')});
  if(process.env.EVIDENCE_DIR) await compactRun.screenshot({path:join(process.env.EVIDENCE_DIR,'running-worktree-ko.png')});
  await page.getByRole('button',{name:'설정',exact:true}).press('Enter');
  await page.getByLabel('언어').selectOption('english');
  await page.getByRole('dialog',{name:'Settings'}).waitFor();
  await page.keyboard.press('Escape');
  await mainLane.press('Enter');
  await page.getByRole('heading',{name:'work',exact:true}).waitFor();
  await runs.getByRole('button',{name:/claude.*Running/i}).press('Enter');
  await opened.getByRole('listitem').filter({hasText:'MCP attached'}).waitFor();
  await opened.getByRole('listitem').filter({hasText:/measure.*Awaiting result/s}).waitFor();
  await summary.press('Enter');
  await search.fill('no matching session');
  assert.equal(await matches.count(),0);
  await panel.getByRole('button',{name:'Stop run'}).press('Enter');
  await panel.getByRole('status').filter({hasText:/Stopped/}).waitFor();
  await search.press('Escape');
  assert.equal(await matches.count(),2);
  assert.equal(await running.count(),0);
  const stopped = panel.getByRole('article',{name:'Latest run'});
  assert.equal((await observe('claude','unavailable')).relay_requests,1);
  await stopped.getByText('Run timeline',{exact:true}).press('Enter');
  assert.match(await stopped.getByRole('listitem').last().innerText(),/Stopped/);
  assert.match(await stopped.getByRole('listitem').nth(2).innerText(),/measure.*No result observed/s);
  assert.ok(await stopped.getByText('Wait for cancellation',{exact:true}).isVisible());
  assert.equal(await stopped.getByText('Measured.',{exact:true}).count(),0);
  await writeFile(join(work,'.fixture-exit'),'');
  await submit('claude','Exit before attachment');
  const failed = panel.getByRole('article',{name:'Latest run'});
  await failed.getByRole('status').filter({hasText:'Run failed'}).waitFor({timeout:5000});
  await failed.getByText('Run timeline',{exact:true}).press('Enter');
  await failed.getByText('No MCP attachment observed.',{exact:true}).waitFor();
  assert.equal(await failed.getByRole('listitem').count(),2);
  assert.equal(await failed.getByText(/MCP attached/).count(),0);
  await workspace.press('Enter');
  const failedRun = runs.getByRole('button',{name:/claude.*Run failed/i});
  await failedRun.getByText('No MCP attachment observed.').waitFor();
  await branchLanes.press('Enter');
  await mainLane.waitFor();
  assert.equal(await lanes.getByText(/agent running/).count(),0);
  await failedRun.press('Enter');
  await failed.getByText('No MCP attachment observed.',{exact:true}).waitFor();
  const end=()=>panel.getByRole('button',{name:'End session'}).press('Enter');
  async function archive() {
    await panel.getByRole('button',{name:'Archive and close'}).press('Enter');
    await page.getByRole('dialog').getByRole('button',{name:'Archive and close'}).press('Enter');
  }
  await archive();
  const history=panel.getByRole('region',{name:'Session history'});
  await history.getByRole('button',{name:/claude.*Runs: 3/i}).press('Enter',{timeout:5000});
  const archived=history.getByRole('article');
  await archived.last().waitFor({timeout:5000});
  assert.equal(await archived.count(),3);
  await archived.first().getByText('Measured.',{exact:true}).waitFor();
  await archived.first().getByText('Run timeline',{exact:true}).press('Enter');
  assert.match(await archived.first().innerText(),/Total tokens\s+464\b/);
  await archived.nth(1).getByText('Run timeline',{exact:true}).press('Enter');
  assert.match(await archived.nth(1).innerText(),/Token usage unavailable/);
  assert.doesNotMatch(await archived.nth(1).innerText(),/USD|Total tokens/);
  await archived.nth(1).getByText('Wait for cancellation',{exact:true}).waitFor();
  await archived.last().getByRole('status').filter({hasText:'Run failed'}).waitFor();
  await archived.last().getByText('Run timeline',{exact:true}).press('Enter');
  await archived.last().getByText('No MCP attachment observed.',{exact:true}).waitFor();
  await history.getByRole('button',{name:'Close history'}).press('Enter');
  await panel.getByText('Sessions on this process: 1').waitFor();
  assert.equal((await events()).some(e=>e.event==='eof'),false);
  assert.ok(directTools && !combined);
  await rm(join(work,'.fixture-exit'));
  await writeFile(join(audit,'SKILL.md'),manualSkill);
  const mode = panel.getByRole('checkbox',{name:'Request Codex Code Mode (experimental)'});
  const editor = panel.getByLabel('Agent request',{exact:true});
  const approveRun = panel.getByLabel(/I trust this worktree/);
  const runButton = panel.getByRole('button',{name:'Run agent'});
  const providerMenu = panel.getByRole('combobox',{name:'Provider',exact:true});
  await mode.press('Space');
  await providerMenu.selectOption('claude');
  await panel.getByText(/Code Mode is unavailable/).waitFor();
  assert.equal(await mode.count(),0);
  await providerMenu.selectOption('codex');
  const session = (await dispatch({kind:'snapshot'})).managed_mcp.sessions[0];
  const lease = session.servers[0].connection;
  assert.ok(lease.tools.includes('ungranted') && !lease.allowed.includes('ungranted'));
  for (const [provider,consent,problem] of [['codex',false,'denied'],['claude',true,'unavailable']]) {
    const rejected = await dispatch({kind:'manage_mcp',input:{root:active,action:{kind:'manage',session:session.id,
      operation:{kind:'launch',id:lease.id,provider,consent,code_mode:true,prompt:'Not authorized'}}}});
    assert.equal(rejected.managed_mcp.problem,problem);
    assert.equal(rejected.managed_mcp.sessions[0].run.id,session.run.id);
  }
  async function compose(prompt) {
    await editor.fill(prompt);
    assert.ok(!await mode.isChecked());
    await approveRun.press('Space');
    await mode.press('Space');
    assert.ok(await runButton.isDisabled());
    await approveRun.press('Space');
    await runButton.press('Enter');
  }
  await compose('Combine two measurements.');
  await panel.getByText('Codex reported an exec call.',{exact:true}).waitFor({timeout:12000});
  const pid=String((await events())[0].pid);
  assert.deepEqual(combined,{visible:directTools,values:[pid,pid]});
  assert.equal((await events()).filter(e=>e.event==='tools/call').length,5);
  await summary.press('Enter');
  assert.equal(await opened.getByRole('listitem').filter({hasText:/measure.*Succeeded/s}).count(),2);
  if(process.env.EVIDENCE_DIR) await opened.screenshot({path:join(process.env.EVIDENCE_DIR,'codex-composed.png')});
  await page.setViewportSize({width:360,height:700});
  const english=opened.getByRole('group',{name:'Run usage'});
  assert.match(await english.innerText(),/Reasoning in output\s+20\b/);
  assert.ok(await english.evaluate(el=>el.scrollWidth<=el.clientWidth && el.getBoundingClientRect().right<=innerWidth));
  await page.getByRole('button',{name:'Settings',exact:true}).press('Enter');
  await page.getByLabel('Language').selectOption('korean');
  await page.getByRole('dialog',{name:'설정'}).waitFor();
  await page.keyboard.press('Escape');
  await compact.getByText('Codex가 exec 호출을 보고했습니다.').waitFor();
  const koreanMode=page.getByRole('checkbox',{name:/Codex 코드 모드 요청/});
  await koreanMode.press('Space');
  const help=page.getByText(/JavaScript로 도구 호출/);
  assert.ok(await help.evaluate(el=>el.scrollWidth<=el.clientWidth && el.getBoundingClientRect().right<=innerWidth));
  if(process.env.EVIDENCE_DIR) await page.screenshot({path:join(process.env.EVIDENCE_DIR,'codex-mode-ko.png')});
  await koreanMode.press('Space');
  await page.getByRole('button',{name:'설정',exact:true}).press('Enter');
  await page.getByLabel('언어').selectOption('english');
  await page.getByRole('dialog',{name:'Settings'}).waitFor();
  await page.keyboard.press('Escape');
  await page.setViewportSize({width:1536,height:1024});
  await compose('No script needed');
  await panel.getByText('No script.',{exact:true}).waitFor({timeout:12000});
  assert.equal((await observe('codex','unavailable')).relay_requests,0);
  await panel.getByText('Code Mode requested. No completed exec call observed.',{exact:true}).waitFor();
  await summary.press('Enter');
  assert.equal(await opened.getByRole('listitem').count(),3);
  assert.match(await opened.innerText(),/Relay requests\s+0\b/);
  assert.match(await opened.innerText(),/Token usage unavailable/);
  await compose('Recover after error');
  await opened.getByText('Measured.',{exact:true}).waitFor();
  await summary.press('Enter');
  await opened.getByRole('listitem').filter({hasText:/measure.*Failed/s}).waitFor();
  assert.match(await opened.getByRole('listitem').last().innerText(),/Completed/);
  const failedEvidence = await observe('codex','partial');
  assert.match(await opened.innerText(),/Partial token usage/);
  assert.match(await opened.innerText(),/Cached in input\s+Unknown/);
  assert.deepEqual(failedEvidence.usage,{quality:'partial',input_tokens:312,output_tokens:64,total_tokens:376,
    cache_read_tokens:null,reasoning_tokens:null,cache_write_tokens:null,estimated_usd:null});
  assert.doesNotMatch(JSON.stringify(failedEvidence),/private argument|private failure detail/);
  if(process.env.EVIDENCE_DIR) await opened.screenshot({path:join(process.env.EVIDENCE_DIR,'tool-error.png')});
  await workspace.press('Enter');
  await codexRun.waitFor();
  assert.match(await codexRun.innerText(),/MCP failure observed/);
  assert.doesNotMatch(await runs.innerText(),/Recover after|measure|private|Measured/);
  if(process.env.EVIDENCE_DIR) await runs.screenshot({path:join(process.env.EVIDENCE_DIR,'relay-warning.png')});
  await codexRun.press('Enter');
  await summary.waitFor();
  assert.ok(await summary.evaluate(el=>el===document.activeElement));
  await summary.press('Enter');
  await search.fill('private failure detail');
  assert.equal(await matches.count(),0);
  await search.fill('measure · failed');
  await matches.getByText('measure · Failed',{exact:true}).waitFor();
  await matches.press('Enter');
  assert.ok(await summary.evaluate(el=>el===document.activeElement));
  await opened.getByRole('listitem').filter({hasText:/measure.*Failed/s}).waitFor();
  await search.press('Escape');
  await page.setViewportSize({width:360,height:700});
  await page.getByRole('button',{name:'Settings',exact:true}).press('Enter');
  await page.getByLabel('Appearance').selectOption('light');
  await page.getByLabel('Language').selectOption('korean');
  await page.getByRole('dialog',{name:'설정'}).waitFor();
  await page.keyboard.press('Escape');
  await compactSearch.fill('실패');
  await page.getByRole('navigation',{name:'세션',exact:true}).getByText('measure · 실패').waitFor();
  await page.getByRole('button',{name:'워크스페이스',exact:true}).press('Enter');
  const warning=koreanRuns.getByRole('button',{name:/codex.*완료.*MCP 호출 실패 확인/i});
  await warning.waitFor();
  assert.ok(await warning.evaluate(el=>el.scrollWidth<=el.clientWidth && el.getBoundingClientRect().right<=innerWidth));
  if(process.env.EVIDENCE_DIR) await koreanRuns.screenshot({path:join(process.env.EVIDENCE_DIR,'relay-warning-ko.png')});
  await warning.press('Enter');
  await compact.getByRole('listitem').filter({hasText:/measure.*실패/s}).waitFor();
  await page.getByRole('button',{name:'설정',exact:true}).press('Enter');
  await page.getByLabel('언어').selectOption('english');
  await page.getByRole('dialog',{name:'Settings'}).waitFor();
  await page.keyboard.press('Escape');
  await page.setViewportSize({width:1536,height:1024});
  await compose('Batch measurements');
  await opened.getByText('Batch measurements',{exact:true}).waitFor();
  await opened.getByText('Measured.',{exact:true}).waitFor();
  await summary.press('Enter');
  await opened.getByText('Additional MCP calls not shown: 1',{exact:true}).waitFor();
  const batch = await observe('codex','aggregate');
  assert.equal(batch.relay_requests,33);
  assert.match(await opened.innerText(),/Relay requests\s+33\b/);
  assert.deepEqual(batch.usage,preflight.find(row=>row.provider==='codex').usage);
  assert.equal(await opened.getByRole('listitem').filter({hasText:/measure.*Succeeded/s}).count(),32);
  const held=waitForCalls(40);
  await compose('Wait for cancellation');
  await held;
  await panel.getByRole('button',{name:'Stop run'}).press('Enter');
  await panel.getByRole('status').filter({hasText:/Stopped/}).waitFor();
  assert.equal((await observe('codex','unavailable')).relay_requests,1);
  assert.ok(!await mode.isChecked());
  assert.equal(skillExposure.size,0);
  await mode.press('Space');
  await archive();
  const codexRecord=history.getByRole('button',{name:/codex.*Runs: 6/i});
  await codexRecord.press('Enter');
  await archived.nth(1).getByText('Codex reported an exec call.').waitFor();
  assert.equal(await archived.getByText('Codex reported an exec call.').count(),3);
  await archived.nth(3).getByText('Run timeline',{exact:true}).press('Enter');
  await archived.nth(3).getByRole('listitem').filter({hasText:/measure.*Failed/s}).waitFor();
  await history.getByRole('button',{name:'Unarchive',exact:true}).press('Enter');
  await history.getByRole('button',{name:/Restored · 1/,pressed:true}).waitFor();
  await codexRecord.press('Enter');
  await history.getByRole('button',{name:'Continue in new session'}).press('Enter');
  await mode.waitFor();
  assert.ok(!await mode.isChecked() && await mode.isDisabled() && await runButton.isDisabled());
  await end();
  await panel.getByRole('button',{name:'End session'}).waitFor({state:'detached'});
  await workspace.press('Enter');
  await page.getByRole('region',{name:'Worktree evidence'}).waitFor();
  assert.equal(await runs.count(),0);
  const records=await events();
  assert.equal(records.filter(e=>e.event==='start').length,1);
  const calls=records.filter(e=>e.event==='tools/call');
  assert.equal(calls.length,40);
  assert.equal(new Set(calls.map(e=>e.id)).size,calls.length);
  assert.equal(records.filter(e=>e.event==='notifications/cancelled').length,2);
  assert.equal(records.at(-1).event,'eof');
  if(process.env.AGENTDESK_USAGE_REPORT) await writeFile(process.env.AGENTDESK_USAGE_REPORT,
    JSON.stringify({source:'synthetic-loopback',clients,preflight},null,2),{flag:'wx',mode:0o600});
  console.log('Passed native usage, direct and nested calls, matching tool visibility, cancellation, historical receipts and final release.');
} finally {
  await browser.close();
  host?.stdin.end();api.close();
  if(host && host.exitCode===null)await once(host,'exit');
  await rm(root,{recursive:true,force:true});
}
