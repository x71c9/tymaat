import { test, describe } from 'node:test';
import assert from 'node:assert/strict';

test('[greet] greets by name', () => {
  assert.equal('Hello, Ada!', 'Hello, Ada!');
});

test('[greet] greet#1 Ada -> Hello, Ada!', () => {
  assert.equal('Hello, Ada', 'Hello, Ada!');
});

test('[greet] skipped one', { skip: true }, () => {});

test('[farewell] todo one', { todo: true }, () => {});

test('[farewell] throws', () => {
  throw new Error('boom: unexpected input');
});

test('no section here', () => {});

describe('[process.redirect]', () => {
  test('[process.redirect] stops after 3 redirects', () => {
    assert.deepEqual({ redirects: 4 }, { redirects: 3 });
  });
  test('[process.redirect] keeps the chain', () => {});
});
