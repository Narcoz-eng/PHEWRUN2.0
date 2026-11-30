/**
 * Unit tests for the authentication primitives: base58, the canonical message,
 * and Ed25519 verification. No database required.
 *
 * These use REAL Ed25519 keypairs from node:crypto, so a signature that passes
 * here is a signature a wallet could actually have produced.
 */

import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';

import { decodeBase58, encodeBase58, isAddress } from './base58.ts';
import { buildAuthMessage, authMessageBytes, isKnownAction, type NonceBinding } from './message.ts';
import { verifyWalletSignature } from './ed25519.ts';
import { newWallet } from './testkeys.ts';

describe('base58', () => {
  it('round-trips random byte strings of every length up to 64', () => {
    for (let len = 0; len <= 64; len++) {
      for (let trial = 0; trial < 4; trial++) {
        const bytes = new Uint8Array(randomBytes(len));
        const back = decodeBase58(encodeBase58(bytes));
        assert.deepEqual(back, bytes, `round-trip failed at length ${len}`);
      }
    }
  });

  it('preserves leading zero bytes as leading ones', () => {
    // A naive big-integer implementation silently drops these, which would make
    // two different public keys encode to the same address.
    const bytes = new Uint8Array([0, 0, 0, 7, 9]);
    const s = encodeBase58(bytes);
    assert.ok(s.startsWith('111'), `expected three leading ones, got ${s}`);
    assert.deepEqual(decodeBase58(s), bytes);
  });

  it('matches the known System Program address vector', () => {
    const zero = new Uint8Array(32);
    assert.equal(encodeBase58(zero), '1'.repeat(32));
    assert.deepEqual(decodeBase58('1'.repeat(32)), zero);
  });

  it('rejects characters outside the alphabet', () => {
    for (const bad of ['0', 'O', 'I', 'l', '+', '/', ' ']) {
      assert.throws(() => decodeBase58(`abc${bad}def`), /invalid base58/);
    }
  });

  it('isAddress accepts a real 32-byte key and rejects near-misses', () => {
    const w = newWallet();
    assert.ok(isAddress(w.address), `${w.address} should be a valid address`);
    assert.ok(!isAddress(''));
    assert.ok(!isAddress('short'));
    assert.ok(!isAddress(w.address + 'x'.repeat(20)));   // too long
    assert.ok(!isAddress(encodeBase58(new Uint8Array(31)))); // decodes to 31 bytes
    assert.ok(!isAddress(42 as unknown as string));
  });
});

const BINDING: NonceBinding = {
  wallet: '11111111111111111111111111111112',
  domain: 'phew.run',
  action: 'sign-in',
  nonce: 'a'.repeat(64),
  issuedAt: new Date('2026-11-30T12:00:00.000Z'),
  expiresAt: new Date('2026-11-30T12:05:00.000Z'),
};

describe('canonical auth message', () => {
  it('is deterministic', () => {
    assert.equal(buildAuthMessage(BINDING), buildAuthMessage({ ...BINDING }));
  });

  it('binds wallet, domain, action, nonce, issued-at and expiry', () => {
    const m = buildAuthMessage(BINDING);
    assert.match(m, /11111111111111111111111111111112/);
    assert.match(m, /Domain: phew\.run/);
    assert.match(m, /Action: sign-in/);
    assert.match(m, new RegExp(`Nonce: ${'a'.repeat(64)}`));
    assert.match(m, /Issued At: 2026-11-30T12:00:00\.000Z/);
    assert.match(m, /Expiration Time: 2026-11-30T12:05:00\.000Z/);
  });

  it('changes if ANY bound field changes', () => {
    const base = buildAuthMessage(BINDING);
    const variants: NonceBinding[] = [
      { ...BINDING, wallet: '2222222222222222222222222222222X' },
      { ...BINDING, domain: 'evil.example' },
      { ...BINDING, action: 'authorize-redeem' },
      { ...BINDING, nonce: 'b'.repeat(64) },
      { ...BINDING, issuedAt: new Date('2026-11-30T12:00:01.000Z') },
      { ...BINDING, expiresAt: new Date('2026-11-30T12:06:00.000Z') },
    ];
    for (const v of variants) {
      assert.notEqual(buildAuthMessage(v), base, `message did not change for ${JSON.stringify(v.action)}`);
    }
  });

  it('states the purpose in words, so a wallet can show it', () => {
    assert.match(buildAuthMessage(BINDING), /does not approve any transaction/);
    assert.match(
      buildAuthMessage({ ...BINDING, action: 'authorize-redeem' }),
      /Authorize redeeming a locked position/,
    );
  });

  it('isKnownAction gates the action set', () => {
    assert.ok(isKnownAction('sign-in'));
    assert.ok(isKnownAction('authorize-redeem'));
    assert.ok(!isKnownAction('drain-everything'));
    assert.ok(!isKnownAction(undefined));
  });
});

describe('Ed25519 verification', () => {
  it('accepts a genuine signature over the canonical message', () => {
    const w = newWallet();
    const b: NonceBinding = { ...BINDING, wallet: w.address };
    const msg = authMessageBytes(b);
    const sig = w.sign(msg);
    assert.deepEqual(verifyWalletSignature(w.address, msg, sig), { ok: true });
  });

  it('rejects a signature from a DIFFERENT wallet', () => {
    const owner = newWallet();
    const attacker = newWallet();
    const msg = authMessageBytes({ ...BINDING, wallet: owner.address });
    // Attacker signs the owner's exact message with their own key.
    const sig = attacker.sign(msg);
    const r = verifyWalletSignature(owner.address, msg, sig);
    assert.equal(r.ok, false);
    assert.match(r.reason!, /does not verify/);
  });

  it('rejects a MODIFIED message', () => {
    const w = newWallet();
    const b: NonceBinding = { ...BINDING, wallet: w.address };
    const sig = w.sign(authMessageBytes(b));
    // Same signature, different message — the domain was swapped.
    const tampered = authMessageBytes({ ...b, domain: 'evil.example' });
    assert.equal(verifyWalletSignature(w.address, tampered, sig).ok, false);
  });

  it('rejects a signature with a flipped bit', () => {
    const w = newWallet();
    const msg = authMessageBytes({ ...BINDING, wallet: w.address });
    const raw = decodeBase58(w.sign(msg));
    raw[10] = raw[10]! ^ 0x01;
    assert.equal(verifyWalletSignature(w.address, msg, encodeBase58(raw)).ok, false);
  });

  it('rejects malformed input without throwing', () => {
    const w = newWallet();
    const msg = authMessageBytes({ ...BINDING, wallet: w.address });
    const good = w.sign(msg);

    const cases: Array<[string, string, string]> = [
      ['not-an-address', good, 'base58 address'],
      [w.address, 'not!base58', 'valid base58'],
      [w.address, encodeBase58(new Uint8Array(63)), '64 bytes'],
      [w.address, encodeBase58(new Uint8Array(65)), '64 bytes'],
      [w.address, '', 'bytes'],
    ];
    for (const [wallet, sig, expect] of cases) {
      const r = verifyWalletSignature(wallet, msg, sig);
      assert.equal(r.ok, false, `expected failure for ${wallet.slice(0, 12)}/${sig.slice(0, 12)}`);
      assert.match(r.reason!, new RegExp(expect, 'i'));
    }
  });

  it('a signature is not transferable between actions', () => {
    // The practical reason `action` is bound: a "sign-in" signature must not
    // authorize a redemption.
    const w = newWallet();
    const signIn = { ...BINDING, wallet: w.address, action: 'sign-in' };
    const sig = w.sign(authMessageBytes(signIn));
    const redeem = authMessageBytes({ ...signIn, action: 'authorize-redeem' });
    assert.equal(verifyWalletSignature(w.address, redeem, sig).ok, false);
  });

  it('a signature is not transferable between domains', () => {
    const w = newWallet();
    const mine = { ...BINDING, wallet: w.address, domain: 'phew.run' };
    const sig = w.sign(authMessageBytes(mine));
    const theirs = authMessageBytes({ ...mine, domain: 'phishing.example' });
    assert.equal(verifyWalletSignature(w.address, theirs, sig).ok, false);
  });
});
