/**
 * base58 (Bitcoin alphabet), as Solana uses for addresses and signatures.
 *
 * Written here rather than pulled in as a dependency: it is an encoding, not
 * cryptography, and two attempts to add crates/packages during this phase both
 * broke dependency resolution. Correctness is pinned by a round-trip property
 * test plus known vectors in base58.test.ts.
 *
 * The alphabet deliberately omits 0, O, I and l because they are visually
 * ambiguous — which is also why a tag containing `l` once produced an invalid
 * test fixture elsewhere in this repo.
 */

const ALPHABET = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';

const INDEX = new Map<string, number>();
for (let i = 0; i < ALPHABET.length; i++) INDEX.set(ALPHABET[i]!, i);

export function encodeBase58(bytes: Uint8Array): string {
  if (bytes.length === 0) return '';

  // Leading zero bytes each become one '1'; they carry no numeric weight.
  let zeros = 0;
  while (zeros < bytes.length && bytes[zeros] === 0) zeros++;

  // Repeated division of a big-endian byte array by 58.
  const input = Array.from(bytes.subarray(zeros));
  const out: number[] = [];
  let start = 0;
  while (start < input.length) {
    let remainder = 0;
    for (let i = start; i < input.length; i++) {
      const acc = remainder * 256 + input[i]!;
      input[i] = Math.floor(acc / 58);
      remainder = acc % 58;
    }
    out.push(remainder);
    while (start < input.length && input[start] === 0) start++;
  }

  return '1'.repeat(zeros) + out.reverse().map((d) => ALPHABET[d]!).join('');
}

export function decodeBase58(s: string): Uint8Array {
  if (s.length === 0) return new Uint8Array(0);

  let zeros = 0;
  while (zeros < s.length && s[zeros] === '1') zeros++;

  const digits: number[] = [];
  for (const ch of s.slice(zeros)) {
    const v = INDEX.get(ch);
    if (v === undefined) throw new Error(`invalid base58 character: ${JSON.stringify(ch)}`);
    digits.push(v);
  }

  const out: number[] = [];
  let start = 0;
  while (start < digits.length) {
    let remainder = 0;
    for (let i = start; i < digits.length; i++) {
      const acc = remainder * 58 + digits[i]!;
      digits[i] = Math.floor(acc / 256);
      remainder = acc % 256;
    }
    out.push(remainder);
    while (start < digits.length && digits[start] === 0) start++;
  }

  return new Uint8Array([...new Array(zeros).fill(0), ...out.reverse()]);
}

/** A Solana address: 32 bytes, base58, 32–44 characters. */
export const BASE58_ADDRESS = /^[1-9A-HJ-NP-Za-km-z]{32,44}$/;

export function isAddress(s: unknown): boolean {
  if (typeof s !== 'string' || !BASE58_ADDRESS.test(s)) return false;
  try {
    return decodeBase58(s).length === 32;
  } catch {
    return false;
  }
}
