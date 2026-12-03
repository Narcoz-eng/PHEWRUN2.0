/**
 * Decode `LockPosition` and the accounts the reconciler reads alongside it.
 *
 * Field offsets mirror the declaration order in
 * `programs/phew-lock/src/state.rs`, and are the same offsets used by
 * `tests/integration/src/lib.rs::read_position` and
 * `tests/validator/src/enc.rs::decode_position`. Three independent decoders of
 * one layout is two too many, so `decode.test.ts` pins them to a golden
 * byte vector that the Rust side produces.
 *
 * Pure: takes bytes, returns values, throws on anything it cannot read. It
 * never guesses — an unexpected length is an error, not a best effort, because
 * a mis-decoded par value would turn a healthy position into a fake shortfall
 * alert (or hide a real one).
 */

import type { Disposition, ProductKind, StoredStatus } from '../../domain/types.ts';

/** Anchor account discriminator length. */
const DISC = 8;

const PRODUCTS: readonly ProductKind[] = ['TOKEN_LOCK', 'LP_CPMM', 'LP_CLMM'];
const DISPOSITIONS: readonly Disposition[] = ['BURN', 'KEEP'];

/** base58, for turning 32 raw bytes back into a pubkey string. */
const B58 = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';

export function toBase58(bytes: Uint8Array): string {
  let zeros = 0;
  while (zeros < bytes.length && bytes[zeros] === 0) zeros++;

  const digits: number[] = [];
  for (let i = zeros; i < bytes.length; i++) {
    let carry = bytes[i]!;
    for (let j = 0; j < digits.length; j++) {
      carry += digits[j]! << 8;
      digits[j] = carry % 58;
      carry = (carry / 58) | 0;
    }
    while (carry > 0) {
      digits.push(carry % 58);
      carry = (carry / 58) | 0;
    }
  }

  let out = '1'.repeat(zeros);
  for (let i = digits.length - 1; i >= 0; i--) out += B58[digits[i]!];
  return out;
}

function key(d: Uint8Array, off: number): string {
  if (off + 32 > d.length) throw new Error(`pubkey at ${off} runs past end (${d.length})`);
  return toBase58(d.subarray(off, off + 32));
}

function u64(d: Uint8Array, off: number): bigint {
  if (off + 8 > d.length) throw new Error(`u64 at ${off} runs past end (${d.length})`);
  return new DataView(d.buffer, d.byteOffset + off, 8).getBigUint64(0, true);
}

function i64(d: Uint8Array, off: number): number {
  if (off + 8 > d.length) throw new Error(`i64 at ${off} runs past end (${d.length})`);
  const v = new DataView(d.buffer, d.byteOffset + off, 8).getBigInt64(0, true);
  // Timestamps and slots are well inside Number's safe range; anything outside
  // it means the bytes are not what we think they are.
  if (v > BigInt(Number.MAX_SAFE_INTEGER) || v < BigInt(-Number.MAX_SAFE_INTEGER)) {
    throw new Error(`i64 at ${off} is outside the safe integer range: ${v}`);
  }
  return Number(v);
}

export interface DecodedLockPosition {
  readonly bump: number;
  readonly asset: string;
  readonly collection: string;
  readonly tokenMint: string;
  readonly tokenProgram: string;
  readonly product: ProductKind;
  readonly amountReceived: bigint;
  readonly unlockTs: number;
  readonly createdTs: number;
  readonly financialTier: number;
  readonly storedStatus: StoredStatus;
  readonly disposition: Disposition | null;
  readonly redeemedTs: number | null;
  readonly redeemedAmount: bigint | null;
  readonly originalDepositor: string;
}

/**
 * Layout (byte offsets from the start of the account, discriminator included):
 *
 *   0    8   anchor discriminator
 *   8    1   bump
 *   9    1   vault_bump
 *   10   32  asset
 *   42   32  collection
 *   74   32  token_mint
 *   106  32  token_program
 *   138  1   product
 *   139  8   amount_received
 *   147  8   unlock_ts
 *   155  8   created_ts
 *   163  1   financial_tier
 *   164  1   stored_status
 *   165  1   disposition tag (0 = None, 1 = Some)
 *   166  1   disposition value, present only when the tag is 1
 *   ...  8   redeemed_ts
 *   ...  8   redeemed_amount
 *   ...  32  original_depositor
 *
 * The variable-width `Option<Disposition>` is why everything after offset 165
 * is computed rather than constant.
 */
export function decodeLockPosition(data: Uint8Array): DecodedLockPosition {
  if (data.length <= 230) {
    throw new Error(`LockPosition account too small: ${data.length} bytes`);
  }

  const product = PRODUCTS[data[138]!];
  if (!product) throw new Error(`unknown ProductKind discriminant ${data[138]}`);

  const statusByte = data[164]!;
  if (statusByte !== 0 && statusByte !== 1) {
    throw new Error(`unknown StoredStatus discriminant ${statusByte}`);
  }
  const storedStatus: StoredStatus = statusByte === 0 ? 'ACTIVE' : 'REDEEMED';

  const tag = data[165]!;
  if (tag !== 0 && tag !== 1) {
    throw new Error(`invalid Option<Disposition> tag ${tag}`);
  }
  let disposition: Disposition | null = null;
  let after = 166;
  if (tag === 1) {
    disposition = DISPOSITIONS[data[166]!] ?? null;
    if (disposition === null) {
      throw new Error(`unknown Disposition discriminant ${data[166]}`);
    }
    after = 167;
  }

  const redeemedTs = i64(data, after);
  const redeemedAmount = u64(data, after + 8);

  return {
    bump: data[DISC]!,
    asset: key(data, 10),
    collection: key(data, 42),
    tokenMint: key(data, 74),
    tokenProgram: key(data, 106),
    product,
    amountReceived: u64(data, 139),
    unlockTs: i64(data, 147),
    createdTs: i64(data, 155),
    financialTier: data[163]!,
    storedStatus,
    disposition,
    // The program leaves these at 0 while ACTIVE. Reporting 0 rather than null
    // would make `redeemedTs` look like the Unix epoch, so an ACTIVE position
    // normalises to null here — which is also what the database stores.
    redeemedTs: storedStatus === 'REDEEMED' ? redeemedTs : redeemedTs === 0 ? null : redeemedTs,
    redeemedAmount:
      storedStatus === 'REDEEMED' ? redeemedAmount : redeemedAmount === 0n ? null : redeemedAmount,
    originalDepositor: key(data, after + 16),
  };
}

/** SPL / Token-2022 token account balance: u64 LE at offset 64. */
export function decodeTokenAmount(data: Uint8Array): bigint {
  if (data.length < 72) throw new Error(`not a token account: ${data.length} bytes`);
  return u64(data, 64);
}

/** `BaseAssetV1.owner`: 1 byte key discriminator, then owner[32]. */
export function decodeAssetOwner(data: Uint8Array): string {
  if (data.length < 33) throw new Error(`not a Core asset: ${data.length} bytes`);
  return key(data, 1);
}

/**
 * Does this account hold the measured shape of a **burned** Core asset?
 *
 * mpl-core 0.12.1 does **not** close a burned asset's account. Measured in
 * `tests/integration/tests/burnprobe.rs` (`p1`):
 *
 * ```
 * post-burn account: len=1  lamports=2155320
 *                    owner=CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d
 *                    non-zero bytes=0  first8=[0]
 * ```
 *
 * The account persists, truncated and zeroed. That matters because the
 * comparator's "the asset is gone" branch keys off `assetOwner === null`, and
 * `null` was only ever produced when the account was **absent** — which a real
 * burn never produces. Without this, a burn was reported as `UNDECODABLE`
 * (severity HIGH, "not a Core asset: 1 bytes") instead of
 * `CHAIN_SELF_INCONSISTENT` (severity CRITICAL, "this position's only
 * redemption credential has been destroyed").
 *
 * Deliberately narrow: present, too short to be an asset, **and entirely
 * zero**. A short account with non-zero bytes is not a burn, it is something
 * unexplained, and that must stay `UNDECODABLE` rather than being quietly
 * reclassified as an expected state.
 */
export function isBurnedAssetAccount(data: Uint8Array): boolean {
  return data.length < 33 && data.every((b) => b === 0);
}

/**
 * `decodeAssetOwner`, but returning `null` for the measured burned shape
 * instead of throwing.
 *
 * `null` means "there is no owner because the asset no longer exists", which
 * is exactly what the comparator's NFT-existence check is looking for.
 */
export function decodeAssetOwnerOrBurned(data: Uint8Array): string | null {
  if (isBurnedAssetAccount(data)) return null;
  return decodeAssetOwner(data);
}

/**
 * The 8-byte Anchor discriminator for an account type:
 * sha256("account:<Name>")[..8]. Used as the `memcmp` filter in
 * `getProgramAccounts` so the sweep reads positions and not config or
 * mint-allow accounts.
 */
export async function accountDiscriminator(name: string): Promise<Uint8Array> {
  const { createHash } = await import('node:crypto');
  return new Uint8Array(createHash('sha256').update(`account:${name}`).digest().subarray(0, 8));
}
