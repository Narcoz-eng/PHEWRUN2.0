/**
 * Program-derived addresses.
 *
 * Built on `@solana/kit`, which is already a dependency, rather than
 * hand-rolled. Deriving a PDA requires rejecting any candidate that lands on
 * the ed25519 curve, and an implementation that skipped that check would
 * silently return a different address than the chain uses — the reconciler
 * would then read an empty vault and report a shortfall on a perfectly healthy
 * position. This is the one place in the reconciler where "nearly right" is
 * worse than absent.
 */

import { getAddressEncoder, getProgramDerivedAddress, type Address } from '@solana/kit';

const encoder = getAddressEncoder();

/**
 * Derive a PDA from seeds that are all pubkeys — which is every derivation the
 * reconciler needs (the vault ATA, seeded `[owner, token_program, mint]`).
 */
export async function findProgramAddress(
  pubkeySeeds: readonly string[],
  programId: string,
): Promise<string> {
  const [pda] = await getProgramDerivedAddress({
    programAddress: programId as Address,
    seeds: pubkeySeeds.map((s) => encoder.encode(s as Address)),
  });
  return pda;
}

/** `["position", asset]` — the binding proof, per state.rs. */
export async function positionPda(asset: string, programId: string): Promise<string> {
  const [pda] = await getProgramDerivedAddress({
    programAddress: programId as Address,
    seeds: [new TextEncoder().encode('position'), encoder.encode(asset as Address)],
  });
  return pda;
}
