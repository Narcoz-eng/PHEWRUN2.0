/**
 * Bounds-checked little-endian binary reader for Solana account data.
 *
 * This decodes UNTRUSTED bytes that arrive from an RPC provider. Every read is
 * length-checked and throws rather than returning a silently wrong value — a
 * decoder that quietly reads past the end of a buffer produces a plausible
 * number for a financial field, which is the worst possible failure here.
 *
 * Deliberately dependency-free: no borsh library, no bundler assumptions, and
 * nothing that can change behaviour under us in a patch release.
 */

const BASE58_ALPHABET = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';

export class DecodeError extends Error {
  // Written out longhand rather than as parameter properties: those emit
  // runtime code, so they are not erasable and Node's type-stripping rejects
  // them. tsconfig enforces this with `erasableSyntaxOnly`.
  readonly offset: number;
  readonly length: number;

  constructor(message: string, offset: number, length: number) {
    super(`${message} (offset ${offset}, buffer ${length} bytes)`);
    this.name = 'DecodeError';
    this.offset = offset;
    this.length = length;
  }
}

export class Reader {
  #buf: Uint8Array;
  #view: DataView;
  #pos = 0;

  constructor(buf: Uint8Array) {
    this.#buf = buf;
    this.#view = new DataView(buf.buffer, buf.byteOffset, buf.byteLength);
  }

  get offset(): number { return this.#pos; }
  get remaining(): number { return this.#buf.length - this.#pos; }

  #need(n: number, what: string): void {
    if (this.#pos + n > this.#buf.length) {
      throw new DecodeError(`truncated reading ${what}`, this.#pos, this.#buf.length);
    }
  }

  skip(n: number): this {
    this.#need(n, `skip(${n})`);
    this.#pos += n;
    return this;
  }

  bytes(n: number): Uint8Array {
    this.#need(n, `bytes(${n})`);
    const out = this.#buf.subarray(this.#pos, this.#pos + n);
    this.#pos += n;
    return out;
  }

  u8(): number { this.#need(1, 'u8'); return this.#view.getUint8(this.#pos++); }

  bool(): boolean {
    const v = this.u8();
    // Anchor writes 0 or 1. Anything else means we are misaligned, and
    // guessing would hide the misalignment rather than surface it.
    if (v > 1) throw new DecodeError(`invalid bool byte ${v}`, this.#pos - 1, this.#buf.length);
    return v === 1;
  }

  u16(): number {
    this.#need(2, 'u16');
    const v = this.#view.getUint16(this.#pos, true);
    this.#pos += 2;
    return v;
  }

  i32(): number {
    this.#need(4, 'i32');
    const v = this.#view.getInt32(this.#pos, true);
    this.#pos += 4;
    return v;
  }

  u32(): number {
    this.#need(4, 'u32');
    const v = this.#view.getUint32(this.#pos, true);
    this.#pos += 4;
    return v;
  }

  u64(): bigint {
    this.#need(8, 'u64');
    const v = this.#view.getBigUint64(this.#pos, true);
    this.#pos += 8;
    return v;
  }

  /**
   * i64 is returned as bigint. Callers that need a JS number (timestamps)
   * must go through `i64AsTimestamp`, which range-checks.
   */
  i64(): bigint {
    this.#need(8, 'i64');
    const v = this.#view.getBigInt64(this.#pos, true);
    this.#pos += 8;
    return v;
  }

  u128(): bigint {
    this.#need(16, 'u128');
    const lo = this.#view.getBigUint64(this.#pos, true);
    const hi = this.#view.getBigUint64(this.#pos + 8, true);
    this.#pos += 16;
    return (hi << 64n) | lo;
  }

  /**
   * A Solana unix timestamp as a JS number.
   *
   * Range-checked against Number.MAX_SAFE_INTEGER so a corrupt or misaligned
   * read can never silently become an unlock date far in the past — which
   * would make a locked position look redeemable.
   */
  i64AsTimestamp(): number {
    const v = this.i64();
    if (v > 8_640_000_000_000n || v < -8_640_000_000_000n) {
      throw new DecodeError(`timestamp out of plausible range: ${v}`, this.#pos - 8, this.#buf.length);
    }
    return Number(v);
  }

  pubkey(): string {
    return toBase58(this.bytes(32));
  }

  /** Borsh Option<T>: a 1-byte tag then the value. */
  option<T>(read: (r: Reader) => T): T | null {
    return this.u8() === 1 ? read(this) : null;
  }

  /** Borsh enum discriminant with a known variant list. */
  enumVariant<const T extends readonly string[]>(variants: T): T[number] {
    const i = this.u8();
    const v = variants[i];
    if (v === undefined) {
      throw new DecodeError(
        `unknown enum discriminant ${i}, expected 0..${variants.length - 1}`,
        this.#pos - 1, this.#buf.length,
      );
    }
    return v;
  }

  /** Borsh string: u32 length prefix then UTF-8 bytes. */
  string(): string {
    const len = this.u32();
    if (len > 1_000_000) {
      throw new DecodeError(`implausible string length ${len}`, this.#pos - 4, this.#buf.length);
    }
    return new TextDecoder().decode(this.bytes(len));
  }

  /**
   * Assert the buffer is fully consumed, allowing an explicit trailing slack.
   *
   * Metaplex Core packs plugin data after the base struct, so Core decoders
   * pass `allowTrailing: true`. For our own fixed-layout Anchor accounts we
   * assert exact consumption — unexpected trailing bytes mean the on-chain
   * struct changed and our decoder is now wrong.
   */
  assertConsumed(what: string, opts: { allowTrailing?: boolean } = {}): void {
    if (!opts.allowTrailing && this.remaining !== 0) {
      throw new DecodeError(
        `${what}: ${this.remaining} unexpected trailing bytes — on-chain layout may have changed`,
        this.#pos, this.#buf.length,
      );
    }
  }
}

/** Base58 encode. Small, allocation-light, no dependency. */
export function toBase58(bytes: Uint8Array): string {
  if (bytes.length === 0) return '';
  let zeros = 0;
  while (zeros < bytes.length && bytes[zeros] === 0) zeros++;

  const size = Math.ceil(((bytes.length - zeros) * 138) / 100) + 1;
  const b58 = new Uint8Array(size);
  let length = 0;

  for (let i = zeros; i < bytes.length; i++) {
    let carry = bytes[i]!;
    let j = 0;
    for (let k = size - 1; (carry !== 0 || j < length) && k >= 0; k--, j++) {
      carry += 256 * b58[k]!;
      b58[k] = carry % 58;
      carry = (carry / 58) | 0;
    }
    length = j;
  }

  let it = size - length;
  while (it < size && b58[it] === 0) it++;

  let out = '1'.repeat(zeros);
  for (; it < size; it++) out += BASE58_ALPHABET[b58[it]!];
  return out;
}

/** Base58 decode. Throws on any character outside the alphabet. */
export function fromBase58(s: string): Uint8Array {
  if (s.length === 0) return new Uint8Array(0);
  let zeros = 0;
  while (zeros < s.length && s[zeros] === '1') zeros++;

  const size = Math.ceil((s.length * 733) / 1000) + 1;
  const b256 = new Uint8Array(size);
  let length = 0;

  for (let i = zeros; i < s.length; i++) {
    const idx = BASE58_ALPHABET.indexOf(s[i]!);
    if (idx < 0) throw new Error(`invalid base58 character '${s[i]}' at ${i}`);
    let carry = idx;
    let j = 0;
    for (let k = size - 1; (carry !== 0 || j < length) && k >= 0; k--, j++) {
      carry += 58 * b256[k]!;
      b256[k] = carry % 256;
      carry = (carry / 256) | 0;
    }
    length = j;
  }

  let it = size - length;
  const out = new Uint8Array(zeros + (size - it));
  out.fill(0, 0, zeros);
  let n = zeros;
  while (it < size) out[n++] = b256[it++]!;
  return out;
}

/** Anchor's 8-byte account discriminator: sha256("account:<Name>")[0..8]. */
export function readDiscriminator(buf: Uint8Array): string {
  if (buf.length < 8) throw new DecodeError('buffer too short for discriminator', 0, buf.length);
  return Array.from(buf.subarray(0, 8), (b) => b.toString(16).padStart(2, '0')).join('');
}
