import { test } from 'node:test';
import assert from 'node:assert/strict';
import { greet, farewell } from '../src/greet.mjs';

test('[greet] greets by name', () => {
  assert.equal(greet('Ada'), 'Hello, Ada!');
});

test('[farewell] says bye', () => {
  assert.equal(farewell('Ada'), 'Bye, Ada!');
});
