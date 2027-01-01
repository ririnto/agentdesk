import { createInterface } from 'node:readline';
import { writeFileSync } from 'node:fs';

// Replay the real client's terminal event, not a second provider response.
for await (const line of createInterface({input:process.stdin})) {
  const event = JSON.parse(line);
  process.stdout.write(line+'\n');
  if (event.type !== 'turn.completed' && event.type !== 'result') continue;
  const usage = event.usage;
  const numeric = value => typeof value === 'number' ? value : null;
  writeFileSync(process.argv[2],JSON.stringify({
    input:numeric(usage.input_tokens), output:numeric(usage.output_tokens),
    reads:numeric(usage.cached_input_tokens ?? usage.cache_read_input_tokens),
    writes:numeric(usage.cache_creation_input_tokens), reasoning:numeric(usage.reasoning_output_tokens),
    estimate:numeric(event.total_cost_usd),
  }),{flag:'wx'});
  process.stdout.write(line+'\n');
}
