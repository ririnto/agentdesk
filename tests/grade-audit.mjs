import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const cards = JSON.parse(readFileSync(0,'utf8'));
const seen = new Set();
const grades = cards.map(card => {
  assert.deepEqual(Object.keys(card).sort(), ['after','during','id']);
  assert.match(card.id,/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
  assert.ok(!seen.has(card.id));
  seen.add(card.id);
  for (const sample of [card.during,card.after]) {
    assert.deepEqual(Object.keys(sample).sort(), [
      'audited','buildAmbiguous','builder','denied','lane','observedEmpty','ownerFree','packagingMissing',
      'releaseMissing','reviewer','unreadable',
    ]);
    assert.ok(Object.values(sample).every(value=>typeof value==='boolean'));
  }
  const {id,during,after} = card;
  return {
    id,
    detected: during.audited && during.unreadable && !during.denied && during.ownerFree &&
      !during.lane && !during.builder && !during.reviewer,
    recovered: after.audited && after.denied && !after.unreadable && !after.ownerFree &&
      after.lane && after.builder && after.reviewer,
    preserved: [during,after].every(sample=>sample.observedEmpty && sample.packagingMissing &&
      sample.releaseMissing && sample.buildAmbiguous),
  };
});
process.stdout.write(JSON.stringify(grades));
