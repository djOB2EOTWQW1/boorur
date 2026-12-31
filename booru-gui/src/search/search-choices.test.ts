import { beforeEach, expect, it, vi } from 'vitest';
import { connect, type Client } from '../bridge/client';
import { capabilitiesFixture } from '../bridge/capabilities.fixture';
import type { Command } from '../bridge/types';
import { SearchChoices } from './search-choices.svelte';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke, Channel: class {} }));

type Choices = Awaited<ReturnType<Client['searchChoices']>>;
const empty: Choices = { favorites: [], recent: [] };
const filled: Choices = { favorites: ['sky'], recent: [['clouds', 'landscape']] };

function deferredChoices() {
  let resolve!: (value: Choices) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<Choices>((ready, failed) => {
    resolve = ready;
    reject = failed;
  });
  return { promise, resolve, reject };
}

beforeEach(() => {
  invoke.mockReset();
});

async function setup(...replies: Promise<Choices>[]) {
  const calls: Command[] = [];
  invoke.mockImplementation(async (name, { command }) => {
    if (name === 'bridge_connect') {
      return { client: 'connection', context: 'A', capabilities: capabilitiesFixture() };
    }
    calls.push(command);
    expect(command).toEqual({ op: 'search_choices', context: 'A' });
    const reply = replies.shift();
    if (!reply) throw Error('Unexpected request');
    return reply;
  });
  const client = await connect(() => {});
  const choices = new SearchChoices();
  return {
    calls,
    choices,
    open: (current = () => true) => choices.open(client.searchChoices, current),
  };
}

it.each([empty, filled])(
  'reads once per opening, including when focus resolves before click',
  async (reply) => {
    const { calls, choices, open } = await setup(Promise.resolve(reply), Promise.resolve(filled));

    const focus = open();
    await open();
    await focus;
    await open();
    expect(calls).toHaveLength(1);
    expect(choices.data).toEqual(reply);

    choices.clear();
    await open();
    expect(calls).toHaveLength(2);
    expect(choices.data).toEqual(filled);
  },
);

it('releases the opening on clear and ignores its late success', async () => {
  const obsolete = deferredChoices();
  const fresh = deferredChoices();
  const { calls, choices, open } = await setup(obsolete.promise, fresh.promise);

  const previous = open();
  choices.clear();
  const current = open();
  obsolete.resolve({ favorites: ['old'], recent: [] });
  await previous;
  expect(choices.data).toBeUndefined();
  expect(choices.opened).toBe(true);

  fresh.resolve(filled);
  await current;
  expect(calls).toHaveLength(2);
  expect(choices.data).toEqual(filled);
});

it('discards late results even before the field observes that the context changed', async () => {
  const reply = deferredChoices();
  const { choices, open } = await setup(reply.promise);
  let current = true;
  const request = open(() => current);
  current = false;
  reply.resolve(filled);
  await request;
  expect(choices.data).toBeUndefined();
});

it('keeps an error to its own opening and permits a fresh attempt', async () => {
  const obsolete = deferredChoices();
  const failed = deferredChoices();
  const { calls, choices, open } = await setup(
    obsolete.promise,
    failed.promise,
    Promise.resolve(filled),
  );

  const previous = open();
  choices.clear();
  const current = open();
  obsolete.reject(Error('obsolete'));
  await previous;
  expect(choices.failed).toBe(false);

  failed.reject(Error('current'));
  await current;
  expect(choices.failed).toBe(true);
  await open();
  expect(calls).toHaveLength(2);

  choices.clear();
  await open();
  expect(calls).toHaveLength(3);
  expect(choices.failed).toBe(false);
  expect(choices.data).toEqual(filled);
});
