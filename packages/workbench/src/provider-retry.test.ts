import test from 'node:test';
import assert from 'node:assert/strict';
import { CompatibleProvider, ProviderRequestError } from './provider.ts';
import { FREE_MODEL_BY_ORIGIN } from './provider-defaults.ts';
const config = { baseUrl: 'https://text.pollinations.ai/openai', apiKey: 'fixture-secret' };
// The free model is named per origin rather than as one global default model.
const freeModel = FREE_MODEL_BY_ORIGIN['https://text.pollinations.ai'];
const answer = () => Response.json({ choices: [{ message: { role: 'assistant', content: 'Ready' }, finish_reason: 'stop' }] });

test('free Pollinations retries transient rejection with identical model, messages and tools', async () => {
  const bodies: string[] = [];
  const p = new CompatibleProvider(config, async (_url, options) => {
    bodies.push(String(options?.body));
    return bodies.length < 3 ? new Response('secret upstream details', { status: bodies.length === 1 ? 503 : 429, headers: { 'retry-after': '0' } }) : answer();
  });
  const result = await p.complete(freeModel, [{ role: 'user', content: 'Hello' }], [{ type: 'function', function: { name: 'write', parameters: { type: 'object' } } }], new AbortController().signal);
  assert.equal(result.message.content, 'Ready');
  assert.equal(bodies.length, 3);
  assert.equal(new Set(bodies).size, 1);
  assert.equal(JSON.parse(bodies[0]!).model, freeModel);
});

test('retry is bounded and excludes paid models, other providers, auth errors and long Retry-After', async () => {
  for (const scenario of [
    { status: 503, expected: 3 },
    { status: 401, expected: 1 },
    { status: 403, expected: 1 },
    { status: 400, expected: 1 },
    { status: 429, wait: '12', expected: 1 },
    { status: 503, model: 'paid/model', expected: 1 },
    { status: 503, baseUrl: 'https://other.example/v1', expected: 1 },
  ]) {
    let calls = 0;
    const p = new CompatibleProvider({ ...config, baseUrl: scenario.baseUrl ?? config.baseUrl }, async () => {
      calls++;
      return new Response('fixture-secret', { status: scenario.status, headers: { 'retry-after': scenario.wait ?? '0' } });
    });
    await assert.rejects(p.complete(scenario.model ?? freeModel, [], [], new AbortController().signal), e => e instanceof ProviderRequestError && e.status === scenario.status && !e.message.includes('fixture-secret'));
    assert.equal(calls, scenario.expected);
  }
});

test('cancellation interrupts backoff without a second request', async () => {
  const controller = new AbortController();
  let calls = 0;
  const p = new CompatibleProvider(config, async () => {
    calls++;
    setTimeout(() => controller.abort(), 10);
    return new Response('', { status: 503, headers: { 'retry-after': '5' } });
  });
  await assert.rejects(p.complete(freeModel, [], [], controller.signal), { name: 'AbortError' });
  assert.equal(calls, 1);
});

test('lost connection and partial streams are never retried', async () => {
  for (const streamed of [false, true]) {
    let calls = 0;
    let visible = '';
    const p = new CompatibleProvider(config, async () => {
      calls++;
      if (!streamed) throw new Error('connection lost');
      return new Response('data: {"choices":[{"delta":{"content":"Partial"}}]}\n\n', { headers: { 'content-type': 'text/event-stream' } });
    });
    await assert.rejects(p.complete(freeModel, [], [], new AbortController().signal, text => { visible += text; }));
    assert.equal(calls, 1);
    assert.equal(visible, streamed ? 'Partial' : '');
  }
});

test('JSON truncation and reasoning-only answers cannot succeed or dispatch tools', async () => {
  for (const choice of [
    { finish_reason: 'length', message: { role: 'assistant', content: null, tool_calls: [{ id: 'x', type: 'function', function: { name: 'write', arguments: '{}' } }] } },
    { finish_reason: 'content_filter', message: { role: 'assistant', content: 'Partial' } },
    { finish_reason: 'stop', message: { role: 'assistant', content: null, reasoning_content: 'Not an answer' } },
  ]) {
    let calls = 0;
    const p = new CompatibleProvider(config, async () => { calls++; return Response.json({ choices: [choice] }); });
    await assert.rejects(p.complete(freeModel, [], [], new AbortController().signal), /truncated|no answer/);
    assert.equal(calls, 1);
  }
});

test('JSON completions without a supported terminal finish reason fail closed', async () => {
  for (const finishReason of [undefined, 'future_stop']) {
    const p = new CompatibleProvider(config, async () => Response.json({
      choices: [{
        message: { role: 'assistant', content: 'Possibly partial answer' },
        ...(finishReason === undefined ? {} : { finish_reason: finishReason }),
      }],
    }));

    await assert.rejects(
      p.complete(freeModel, [{ role: 'user', content: 'Answer' }], [], new AbortController().signal),
      /invalid completion status/i,
    );
  }
});
test('Chat Completions exposes text and refusal content parts', async () => {
  for (const { message, expected } of [
    {
      message: { role: 'assistant', content: null, refusal: 'I cannot help with that request.' },
      expected: 'I cannot help with that request.',
    },
    {
      message: { role: 'assistant', content: [{ type: 'refusal', refusal: 'I cannot help with that request.' }] },
      expected: 'I cannot help with that request.',
    },
    {
      message: { role: 'assistant', content: [{ type: 'text', text: 'The answer.' }] },
      expected: 'The answer.',
    },
  ]) {
    const p = new CompatibleProvider(config, async () => Response.json({
      choices: [{ finish_reason: 'stop', message }],
    }));

    const reply = await p.complete(
      freeModel,
      [{ role: 'user', content: 'Do something' }],
      [],
      new AbortController().signal,
    );

    assert.equal(reply.message.content, expected);
  }
});

test('Chat Completions rejects unsupported content parts', async () => {
  const p = new CompatibleProvider(config, async () => Response.json({
    choices: [{
      finish_reason: 'stop',
      message: { role: 'assistant', content: [{ type: 'audio', data: 'not-text' }] },
    }],
  }));

  await assert.rejects(
    p.complete(freeModel, [], [], new AbortController().signal),
    /invalid response/i,
  );
});
test('Chat Completions normalizes legacy function_call responses', async () => {
  const p = new CompatibleProvider(config, async () => Response.json({
    choices: [{
      finish_reason: 'function_call',
      message: {
        role: 'assistant',
        content: null,
        function_call: { name: 'lookup', arguments: '{"key":"x"}' },
      },
    }],
  }));

  const reply = await p.complete(
    freeModel,
    [{ role: 'user', content: 'Look this up' }],
    [{ type: 'function', function: { name: 'lookup', parameters: { type: 'object' } } }],
    new AbortController().signal,
  );
  const call = reply.message.tool_calls?.[0];
  assert.ok(call);
  assert.ok(call.id);
  assert.equal(call.function.name, 'lookup');
  assert.equal(call.function.arguments, '{"key":"x"}');
});
test('Chat Completions rejects malformed or mixed legacy and modern calls', async () => {
  for (const message of [
    {
      role: 'assistant',
      content: null,
      function_call: { name: 'lookup', arguments: 5 },
    },
    {
      role: 'assistant',
      content: null,
      function_call: { name: 'lookup', arguments: '{}' },
      tool_calls: [{
        id: 'modern',
        type: 'function',
        function: { name: 'lookup', arguments: '{}' },
      }],
    },
  ]) {
    const p = new CompatibleProvider(config, async () => Response.json({
      choices: [{ finish_reason: 'function_call', message }],
    }));
    await assert.rejects(
      p.complete(freeModel, [], [], new AbortController().signal),
      /invalid tool calls/i,
    );
  }
});
