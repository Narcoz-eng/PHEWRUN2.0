/**
 * Ed25519 signature verification.
 *
 * Uses Node's built-in `node:crypto`, which is backed by OpenSSL — a
 * maintained, audited implementation. No hand-rolled curve arithmetic, and no
 * third-party signature library: the project has already had two dependency
 * additions break resolution this phase, and a signature verifier is the last
 * place to accept that risk.
 *
 * Solana public keys and signatures are raw bytes (32 and 64). Node's
 * `createPublicKey` wants SPKI DER, so the raw key is wrapped in the fixed
 * 12-byte Ed25519 SPKI prefix. That prefix is a constant, not a parser, so
 * there is no attacker-controlled DER being decoded here.
 */

import { createPublicKey, verify as cryptoVerify } from 'node:crypto';
import { decodeBase58, isAddress } from './base58.ts';

/**
 * DER prefix for an Ed25519 SubjectPublicKeyInfo:
 *   SEQUENCE(42) { SEQUENCE(5) { OID 1.3.101.112 } BIT STRING(33) { 0x00 ... } }
 */
const SPKI_ED25519_PREFIX = Buffer.from('302a300506032b6570032100', 'hex');

function publicKeyFromRaw(raw: Uint8Array) {
  if (raw.length !== 32) throw new Error(`ed25519 public key must be 32 bytes, got ${raw.length}`);
  return createPublicKey({
    key: Buffer.concat([SPKI_ED25519_PREFIX, Buffer.from(raw)]),
    format: 'der',
    type: 'spki',
  });
}

export interface VerifyResult {
  ok: boolean;
  reason?: string;
}

/**
 * Verify `signature` over `message` for the base58 Solana address `wallet`.
 *
 * Returns a result rather than throwing, and never distinguishes *why* a
 * cryptographic check failed in the value it reports to a caller that will put
 * it on the wire — the `reason` is for logs and tests.
 *
 * Any malformed input is a failure, not an exception: a caller must not be able
 * to turn a bad signature into a 500 and learn something from the difference.
 */
export function verifyWalletSignature(
  wallet: string,
  message: Uint8Array,
  signatureBase58: string,
): VerifyResult {
  if (!isAddress(wallet)) return { ok: false, reason: 'wallet is not a 32-byte base58 address' };

  let sig: Uint8Array;
  try {
    sig = decodeBase58(signatureBase58);
  } catch {
    return { ok: false, reason: 'signature is not valid base58' };
  }
  if (sig.length !== 64) return { ok: false, reason: `signature must be 64 bytes, got ${sig.length}` };

  let key;
  try {
    key = publicKeyFromRaw(decodeBase58(wallet));
  } catch (e) {
    return { ok: false, reason: `public key rejected: ${(e as Error).message}` };
  }

  try {
    // `null` algorithm: for Ed25519 the digest is part of the scheme.
    const ok = cryptoVerify(null, Buffer.from(message), key, Buffer.from(sig));
    return ok ? { ok: true } : { ok: false, reason: 'signature does not verify' };
  } catch (e) {
    return { ok: false, reason: `verification error: ${(e as Error).message}` };
  }
}
