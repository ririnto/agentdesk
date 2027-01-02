import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { randomInt, randomUUID } from 'node:crypto';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

function shuffle(rows) {
  const result = rows.slice();
  for (let i = result.length - 1; i > 0; i--) {
    const j = randomInt(i + 1);
    [result[i], result[j]] = [result[j], result[i]];
  }
  return result;
}

function grade(cards) {
  return JSON.parse(execFileSync(process.execPath,[fileURLToPath(new URL('./grade-audit.mjs', import.meta.url))],{
    input:JSON.stringify(cards),encoding:'utf8',stdio:['pipe','pipe','pipe'],
  }));
}

export async function studyAudit({fixture, evidence, atlas, startHost, newPage, journal}) {
  const steps = JSON.parse(await readFile('.claude/skills/audit-candidate/procedure.json','utf8'));
  const phases = steps.map(step => ['watch','refresh'].indexOf(step));
  assert.ok(phases.every((phase,i) => phase >= 0 && (!i || phase > phases[i-1])), 'Invalid audit step or order');
  const plans = {manual:['refresh'], candidate:steps, withoutRefresh:steps.filter(step=>step!=='refresh')};
  const order = [1,2].flatMap(block => shuffle(Object.keys(plans)).map(arm=>({block,arm,id:randomUUID()})));
  const original = await readFile(journal);
  async function observe({id,arm}, substituteOwners=false) {
    const profile = await mkdtemp(join(fixture,'study-'));
    const file = join(profile,'queue-9-simulation.json');
    await writeFile(file,original);
    const host = startHost('en',profile);
    let page;
    try {
      await host.send({kind:'open',path:atlas});
      let completed = 0;
      const send = async request => {
        const result = await host.send(request);
        if (request.kind === 'audit_pull_history') {
          completed++;
          if (substituteOwners) {
            const {observed,simulation} = result.queue_history;
            const interrupted = simulation.state==='unreadable';
            simulation.roles = {lane:interrupted?'Performance':'Feature',builder:3,reviewer:4};
            if (!interrupted) observed.roles = {lane:'Performance',builder:1,reviewer:2};
          }
        }
        return result;
      };
      page = await newPage({send},{width:1280,height:800});
      await page.clock.install();
      const pull = page.locator('.pull-identity');
      await pull.getByText('GitHub pull request identity',{exact:true}).press('Enter');
      await pull.getByLabel('Repository (owner/name)').fill('fictional/atlas');
      await pull.getByLabel('Pull request number').fill('1');
      await pull.getByRole('button',{name:'Read GitHub identity'}).press('Enter');
      const panel = pull.getByRole('region',{name:'Integration blocked'});
      await panel.getByRole('button',{name:/Independent review.*No candidate/}).press('Enter');
      const denied = panel.getByText('Simulation: Changes requested',{exact:true});
      const unreadable = panel.getByText('Simulation: Cannot replay journal',{exact:true});
      const cadence = panel.getByRole('group',{name:'Local audit interval'});
      const simulation = panel.getByRole('group',{name:'Simulation · Feature',exact:true});
      const observedOwners = panel.getByRole('group',{name:/^Observed · /});
      const simulatedOwners = panel.getByRole('group',{name:/^Simulation · /});
      const sample = async () => ({
        audited:completed === 1,
        observedEmpty:await panel.getByText('Observed: No candidate',{exact:true}).isVisible() && await observedOwners.count()===0,
        packagingMissing:await panel.getByText('Missing check: Packaging',{exact:true}).isVisible(),
        releaseMissing:await panel.getByText('Missing check: Release verification',{exact:true}).isVisible(),
        buildAmbiguous:await panel.getByText('Multiple reports: Build',{exact:true}).isVisible(),
        denied:await denied.isVisible(), unreadable:await unreadable.isVisible(),
        ownerFree:await simulatedOwners.or(observedOwners).count()===0,
        lane:await simulation.isVisible(),
        builder:await simulation.getByText('Builder · Agent 1',{exact:true}).isVisible(),
        reviewer:await simulation.getByText('Reviewer · Agent 2',{exact:true}).isVisible(),
      });
      await denied.waitFor();
      const initial = await sample();
      assert.ok(initial.lane && initial.builder && initial.reviewer && initial.observedEmpty);
      assert.ok(initial.packagingMissing && initial.releaseMissing && initial.buildAmbiguous);
      const previous = await cadence.getByRole("radio", {checked:true}).inputValue();
      const watch = plans[arm].includes('watch');
      if (watch) {
        await cadence.getByRole('radio',{name:'Every minute'}).click();
        await cadence.getByRole('radio',{name:'Every minute',checked:true}).waitFor();
      }
      await writeFile(file,'{');
      await page.clock.fastForward(61000);
      if (watch) await unreadable.waitFor({timeout:5000});
      const during = await sample();
      assert.equal(await readFile(file,'utf8'),'{');
      completed = 0;
      await writeFile(file,original);
      if (plans[arm].includes('refresh')) {
        await panel.getByRole('button',{name:'Audit local journals'}).press('Enter');
        await denied.waitFor();
        if (!watch) await panel.getByText('No change in either journal’s candidate evidence.').waitFor();
      }
      const after = await sample();
      if (watch) {
        const original = cadence.getByRole('radio').and(cadence.locator(`input[value="${previous}"]`));
        await original.click();
        await original.and(cadence.getByRole('radio',{checked:true})).waitFor();
      }
      assert.deepEqual(await readFile(file),original);
      return {id,during,after};
    } finally {
      await page?.close();
      host.close();
      await rm(profile,{recursive:true,force:true});
    }
  }
  const cards = [];
  for (const slot of order) cards.push(await observe(slot));
  assert.throws(()=>grade([{...cards[0],arm:'leaked'}]));
  assert.throws(()=>grade([cards[0],cards[0]]));
  const grades = grade(shuffle(cards));
  assert.equal(grades.length,order.length);
  const rows = order.map(slot=>{
    const result = grades.find(grade=>grade.id===slot.id);
    assert.ok(result);
    return {...slot,...result};
  });
  await writeFile(join(evidence,'audit-study.json'),JSON.stringify({plans,cards,rows},null,2));
  for (const row of rows) {
    assert.ok(row.preserved);
    assert.equal(row.detected,row.arm!=='manual');
    assert.equal(row.recovered,row.arm!=='withoutRefresh');
  }
  const complete = cards.find(card=>card.id===rows.find(row=>row.arm==='candidate').id);
  for (const field of ['audited','lane','builder','reviewer']) {
    const [control] = grade([{...complete,after:{...complete.after,[field]:false}}]);
    assert.equal(control.recovered,false,`Recovered without ${field}`);
  }
  const [leak] = grade([{...complete,during:{...complete.during,builder:true}}]);
  assert.equal(leak.detected,false);
  const substituted = await observe({id:randomUUID(),arm:'candidate'},true);
  assert.deepEqual(grade([substituted]),[{id:substituted.id,detected:false,recovered:false,preserved:false}]);
  for (const phase of ['during','after']) {
    for (const field of ['observedEmpty','packagingMissing','releaseMissing','buildAmbiguous']) {
      const [loss] = grade([{...complete,[phase]:{...complete[phase],[field]:false}}]);
      assert.equal(loss.preserved,false,`Preserved without ${field} ${phase}`);
    }
  }
}
