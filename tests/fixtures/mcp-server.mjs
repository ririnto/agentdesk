import { appendFileSync, existsSync, mkdirSync, realpathSync, renameSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { createInterface } from 'node:readline';

const [, , trace, era = 'modern'] = process.argv;
const record = event => appendFileSync(trace, JSON.stringify({ pid: process.pid, ...event }) + '\n');
const send = body => process.stdout.write(JSON.stringify({ jsonrpc: '2.0', ...body }) + '\n');
const complete = (id, value) => send({id, result: {resultType: 'complete', content: [{type:'text', text:String(value)}]}});
const version = '2026-07-28';
const capabilities = {tools:{}};
const cached = {resultType:'complete', cacheScope:'private', ttlMs:0};
let pending;
let cancelled;
let waiter;
const first = !existsSync(trace);
record({event:'start', inherited:Boolean(process.env.AGENTDESK_FIXTURE_HEAD)});
for await (const line of createInterface({input:process.stdin})) {
  const {id, method, params, error} = JSON.parse(line);
  record({event:method ?? 'reply', id, error:error?.code, version:params?.protocolVersion ?? params?._meta?.['io.modelcontextprotocol/protocolVersion']});
  switch (method) {
    case 'server/discover':
      if (era === 'legacy' || era === 'cwd-only') send({id,error:{code:-32602,message:'Initialize first'}});
      else send({id,result:{...cached, capabilities, supportedVersions:[era === 'future' ? '2099-01-01' : version]}});
      break;
    case 'initialize': {
      const serverInfo = era === 'cwd-only' ? {name:'codegraph',version:'1.6.7'} : {name:'fixture',version:'1'};
      send({id,result:{protocolVersion:'2025-11-25', capabilities, serverInfo}});
      break;
    }
    case 'tools/list':
      if (era === 'replace-directory' && first) {
        const cwd = process.cwd();
        if (cwd !== join(realpathSync(dirname(trace)), 'build')) throw new Error('Expected the disposable build folder');
        renameSync(cwd, `${cwd}-previous`);
        mkdirSync(cwd);
        process.exit(1);
      }
      if (era === 'always-exit' || (era === 'exit-once' && first)) process.exit(1);
      if (era === 'refuse') {
        send({id,error:{code:-32603,message:'Inventory refused'}});
        break;
      }
      const tools = [{name:'measure',inputSchema:{type:'object'}}];
      if (era === 'restricted') tools.push({name:'ungranted',inputSchema:{type:'object'}});
      send({id,result:{...cached, tools}});
      break;
    case 'resources/list':
      send({id,result:{...cached,resources:[]}});
      break;
    case 'resources/templates/list':
      send({id,result:{...cached,resourceTemplates:[]}});
      break;
    case 'tools/call': {
      const {action} = params.arguments;
      if (action === 'rejected') {
        send({id,result:{resultType:'complete',isError:true,content:[{type:'text',text:'private failure detail'}]}});
        break;
      }
      if (action === 'crash') process.exit(1);
      if (action === 'hold' || action === 'pair') {
        send({method:'notifications/progress',params:{progressToken:params._meta.progressToken,progress:action === 'pair' ? 31 : 72}});
        if (action === 'pair') pending = id;
      } else if (action === 'release') {
        complete(id, 14);
        complete(pending, 27);
      } else if (action === 'cancelled') {
        if (cancelled !== undefined) complete(id,cancelled);
        else waiter=id;
      } else if (action === 'changed') {
        send({method:'notifications/tools/list_changed'});
      } else if (action === 'callback') {
        send({id:'callback',method:'sampling/createMessage',params:{messages:[],maxTokens:8}});
        pending=id;
      } else if (era === 'cwd-only') complete(id, process.cwd());
      else complete(id,process.pid);
      break;
    }
    case 'notifications/cancelled':
      cancelled=params.requestId;
      if (waiter !== undefined) complete(waiter,cancelled);
      break;
    case undefined:
      if (id === 'callback') complete(pending,error?.code);
      break;
  }
}
record({event:'eof'});
