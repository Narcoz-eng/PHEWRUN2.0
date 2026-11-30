/**
 * The canonical authentication message.
 *
 * The single most important property: this message is built ONLY from values
 * the server itself stored when it issued the nonce. The client never supplies
 * the message, and the server never parses a client-supplied one. A "modified
 * message" attack therefore has nothing to modify — the bytes being verified
 * are reconstructed, not received.
 *
 * Every field is bound for a reason:
 *
 *   wallet     — a signature is only meaningful against a specific key, and
 *                binding it in the text stops a signature for wallet A being
 *                presented as wallet B's.
 *   domain     — without it, any other site that asks for a Phew-Run-shaped
 *                message could harvest signatures that authenticate here.
 *   action     — without it, a signature gathered for a harmless purpose
 *                ("sign-in") could be replayed against a privileged one
 *                ("authorize-redeem").
 *   nonce      — single use, server-generated, unpredictable.
 *   issuedAt   — bounds how stale a signature may be.
 *   expiresAt  — the hard deadline; also enforced in SQL by claim_nonce.
 *
 * The format is deliberately human-readable so a wallet can show the user what
 * they are actually agreeing to.
 */

export const KNOWN_ACTIONS = [
  'sign-in',
  'link-wallet',
  'authorize-listing',
  'authorize-redeem',
] as const;

export type AuthAction = (typeof KNOWN_ACTIONS)[number];

export function isKnownAction(a: unknown): a is AuthAction {
  return typeof a === 'string' && (KNOWN_ACTIONS as readonly string[]).includes(a);
}

export interface NonceBinding {
  wallet: string;
  domain: string;
  action: string;
  nonce: string;
  issuedAt: Date;
  expiresAt: Date;
}

const PURPOSE: Record<string, string> = {
  'sign-in': 'Sign in to Phew Run. This does not approve any transaction or move any funds.',
  'link-wallet': 'Link this wallet to your Phew Run profile.',
  'authorize-listing': 'Authorize listing a locked position for sale.',
  'authorize-redeem': 'Authorize redeeming a locked position.',
};

/**
 * Build the exact text to be signed. Pure and deterministic: the same binding
 * always produces byte-identical output, which is what makes verification
 * reproducible on the server.
 */
export function buildAuthMessage(b: NonceBinding): string {
  const purpose = PURPOSE[b.action] ?? `Authorize the action "${b.action}" on Phew Run.`;
  // Newline-delimited, fixed field order. No JSON: key order and whitespace in
  // JSON are not guaranteed stable across implementations, and a message whose
  // bytes can vary cannot be reconstructed reliably.
  return [
    `${b.domain} wants you to sign in with your Solana account:`,
    b.wallet,
    '',
    purpose,
    '',
    `Domain: ${b.domain}`,
    `Action: ${b.action}`,
    `Nonce: ${b.nonce}`,
    `Issued At: ${b.issuedAt.toISOString()}`,
    `Expiration Time: ${b.expiresAt.toISOString()}`,
  ].join('\n');
}

export function authMessageBytes(b: NonceBinding): Uint8Array {
  return new TextEncoder().encode(buildAuthMessage(b));
}
