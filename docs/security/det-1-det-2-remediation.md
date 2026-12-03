# DET-1 and DET-2 — remediation proposals

**Status: PROPOSALS. No production interface has been changed.** The direction
of 2026-12-03 requires *"Do not silently change production interfaces"* and
asks for exact interface changes, backward compatibility, tests and operational
behaviour. Each proposal below is complete enough to implement and is **not
implemented.**

Date: 2026-12-03 · Deliverable **9**. Both findings were discovered while
building the §7 classification table, not by a report from production — there
is no production.

The two are **separate issues with separate approvals**. They touch the same
file and must not be bundled into one change: DET-1 adds a check, DET-2
changes how an existing failure is labelled.

---

## DET-1 — a wrong account owner is undetectable

### 1.1 The defect

`backend/src/modules/reconcile/service.ts:58`

```ts
/** Raw account bytes, or `null` when the account does not exist. */
account(pubkey: string): Promise<Uint8Array | null>;
```

The reader returns bytes and **discards the account's owner program.** So the
reconciler cannot tell a genuine mpl-core asset from any other account that
happens to be ≥33 bytes with a `1` in its first byte. An asset-shaped account
at the expected address reconciles **cleanly** even if mpl-core does not own
it.

The owner is already in the RPC response — `getAccountInfo` returns
`value.owner` — and `RpcChainReader.account()` throws it away at line 357.
**The information is free; it is being dropped.**

### 1.2 Reachability, stated honestly

**Low.** The asset address comes from `position.asset`, written by the program
itself at creation and immutable thereafter, and the position account is
fetched by `getProgramAccounts` filtered on the program ID and the account
discriminator. For this to matter, an attacker must place a crafted account at
an address the program already committed to — and `create_token_lock` requires
the asset to be a fresh `Signer` created by mpl-core in that same instruction.

So this is **defence in depth, not a live exploit.** It is worth fixing because
the check costs nothing and because the three things it would verify are each
load-bearing elsewhere.

### 1.3 Proposed interface change — exact

Replace the single-purpose accessor with one that returns what the RPC already
gives:

```ts
/** An account's bytes together with the program that owns it. */
export interface AccountInfo {
  readonly data: Uint8Array;
  /** Base58 owner program. Checked, never assumed. */
  readonly owner: string;
}

export interface ChainReader {
  headSlot(): Promise<number>;
  listPositionAccounts(): Promise<ReadonlyArray<{ pubkey: string; data: Uint8Array }>>;
  /**
   * Account bytes AND owner, or `null` when the account does not exist.
   *
   * The owner is returned because discarding it made a wrong-owner account
   * indistinguishable from a genuine one (DET-1). Callers MUST check it.
   */
  accountInfo(pubkey: string): Promise<AccountInfo | null>;
  vaultAddress(positionPda: string, mint: string, tokenProgram: string): Promise<string>;
}
```

`RpcChainReader.account()` becomes:

```ts
async accountInfo(pubkey: string): Promise<AccountInfo | null> {
  const r = (await this.call('getAccountInfo', [
    pubkey,
    { encoding: 'base64', commitment: 'finalized' },
  ])) as { value: { data: [string, string]; owner: string } | null };
  if (!r?.value) return null;
  return {
    data: new Uint8Array(Buffer.from(r.value.data[0], 'base64')),
    owner: r.value.owner,
  };
}
```

### 1.4 The three checks it enables

| Account | Expected owner | Source of the expectation |
|---|---|---|
| the asset | `CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d` | `mpl_core::ID`, pinned; the same constant `redeem` enforces via `Account<'info, BaseAssetV1>` |
| the vault | `position.tokenProgram` | **recorded in the position account itself** — not a constant, so the check is per position and covers both the legacy SPL Token and Token-2022 |
| the position | the program ID | already implied by `getProgramAccounts`, so this one is a cheap consistency assertion rather than a new guarantee |

The vault row is the valuable one: the expectation comes from the position's own
immutable record, so a vault owned by the wrong token program is caught without
trusting a hard-coded constant.

### 1.5 New divergence

```ts
code:     'WRONG_ACCOUNT_OWNER',
severity: 'CRITICAL',
action:   'ALERT_ONLY',
detail:   `${role} account ${pubkey} is owned by ${actual}, expected ${expected}`,
```

**Why CRITICAL and not HIGH:** if the asset at `position.asset` is not owned by
mpl-core, `redeem` cannot load it — Anchor enforces the owner — so the position
is **unredeemable and the principal is stranded**, the same consequence as a
burn. The severity follows the financial outcome, not the likelihood.

**Why ALERT_ONLY:** nothing in the database can fix chain state. Consistent
with the burned-asset finding, which is ALERT_ONLY for the same reason.

### 1.6 Backward compatibility

| Consumer | Impact | Action |
|---|---|---|
| `ChainReader` implementors | **Breaking.** `account` → `accountInfo`, different return type. | Two sites: `RpcChainReader`, plus the test fakes. |
| `snapshotPosition` | call sites change | mechanical |
| `compare.ts` | additive — one new code | existing codes unchanged |
| Database / migrations | **none.** Divergences are not persisted by code; `details` is `unknown` JSON. | none |
| HTTP API | additive: one more possible `code` value | consumers must not switch exhaustively on `code` without a default — already true |

**An additive, optional method was considered and rejected.** Making
`accountInfo` optional and falling back to `account` keeps every implementation
compiling, and a reader that does not implement it then **silently skips the
owner check** — which is precisely the class of defect DET-1 is. A breaking
change across two implementations is cheaper than a check that can quietly not
run.

### 1.7 Tests required

| # | Test | Asserts |
|---|---|---|
| 1 | asset owned by mpl-core | no `WRONG_ACCOUNT_OWNER` |
| 2 | asset owned by the System program, bytes otherwise valid | CRITICAL / ALERT_ONLY, and **no repair planned** |
| 3 | asset owned by Token-2022 (plausible-looking wrong owner) | same |
| 4 | vault owned by the legacy SPL Token program when `position.tokenProgram` is Token-2022 | CRITICAL, detail names both programs |
| 5 | vault owned by the program recorded in the position | clean — the negative control that proves the check reads the position, not a constant |
| 6 | a **burned** asset (1 zero byte, owner mpl-core) | still `CHAIN_SELF_INCONSISTENT`, **not** `WRONG_ACCOUNT_OWNER` — the two must not collide |
| 7 | `RpcChainReader.accountInfo` against a recorded `getAccountInfo` response | the owner is parsed and propagated |
| 8 | `accountInfo` returns `null` for a missing account | absence is still absence, not a wrong owner |

Test 6 is the one that matters: a burn and a wrong owner must not be confused,
in either direction.

### 1.8 Operational behaviour

Pages as a CRITICAL custody finding on the existing path. It should be
**exceptionally rare** — if it ever fires in production the first hypothesis is
an RPC node returning wrong data, not an attack, and the response is to
re-query against a second endpoint before acting.

---

## DET-2 — a transient RPC failure is reported as a corrupt position

### 2.1 The defect

`backend/src/modules/reconcile/service.ts:168-174`

```ts
for (const a of accounts) {
  try {
    chainPositions.push(await snapshotPosition(reader, a.pubkey, a.data, observedSlot));
  } catch (e) {
    undecodable.push({ pubkey: a.pubkey, error: (e as Error).message });
  }
}
```

Everything that throws becomes `UNDECODABLE` / **HIGH** / `QUARANTINE`. But
three unrelated things throw there:

| Cause | What it means | Current label |
|---|---|---|
| `fetch` rejects, HTTP 503, JSON-RPC error | **the node is unwell; we learned nothing** | `UNDECODABLE` / HIGH |
| `decodeLockPosition` on malformed bytes | **genuinely corrupt chain data** | `UNDECODABLE` / HIGH |
| a bug in our own decoder | a defect | `UNDECODABLE` / HIGH |

**The per-account guard is correct** — one bad account must not hide the rest.
**The label is wrong.** A flaky endpoint pages the operator with "this position
is corrupt" once per position it touches, which is the fastest available way to
train people to ignore a HIGH finding. That is the alert-fatigue failure that
`0007` and `0008` exist to prevent, reappearing one level up.

### 2.2 Proposed change — exact

**Step 1.** A typed error, thrown only by the transport:

```ts
/**
 * The chain could not be read. **Not** evidence about the position.
 *
 * Thrown only by transport failures - network, HTTP status, JSON-RPC error
 * objects. Never thrown by a decoder: malformed bytes are a finding about the
 * data, and must stay distinguishable from not having seen the data.
 */
export class TransientChainError extends Error {
  readonly transient = true as const;
  constructor(message: string, readonly cause?: unknown) {
    super(message);
    this.name = 'TransientChainError';
  }
}
```

`RpcChainReader.call()` wraps its three failure modes:

```ts
private async call(method: string, params: unknown[]): Promise<unknown> {
  let res: Response;
  try {
    res = await fetch(this.#endpoint, { /* unchanged */ });
  } catch (e) {
    throw new TransientChainError(`${method}: network failure`, e);
  }
  if (!res.ok) throw new TransientChainError(`${method}: HTTP ${res.status}`);
  const body = (await res.json()) as { result?: unknown; error?: unknown };
  if (body.error) throw new TransientChainError(`${method}: ${JSON.stringify(body.error)}`);
  return body.result;
}
```

**Step 2.** The sweep classifies rather than lumping:

```ts
const unread: Array<{ pubkey: string; error: string }> = [];

for (const a of accounts) {
  try {
    chainPositions.push(await withRetry(() =>
      snapshotPosition(reader, a.pubkey, a.data, observedSlot)));
  } catch (e) {
    if (e instanceof TransientChainError) unread.push({ pubkey: a.pubkey, error: e.message });
    else undecodable.push({ pubkey: a.pubkey, error: (e as Error).message });
  }
}
```

**Step 3.** A distinct finding:

```ts
code:     'CHAIN_READ_FAILED',
severity: 'MEDIUM',
action:   'RETRY',
detail:   `position not read this sweep after ${attempts} attempts: ${error}`,
```

**Step 4.** Run-level aggregation, so an outage is one alert and not N:

```ts
// An endpoint that is down is ONE problem. Emitting it per position is the
// alert-fatigue bug this fix exists to remove.
if (unread.length > Math.max(3, accounts.length * 0.1)) {
  // replace the individual CHAIN_READ_FAILED findings with one run-level
  // CHAIN_UNAVAILABLE at severity HIGH, action RETRY, carrying the count.
}
```

### 2.3 The invariant that must not be lost

> **A sweep that did not read every position is never `clean`.**

`clean` is currently `divergences.length === 0`. `CHAIN_READ_FAILED` and
`CHAIN_UNAVAILABLE` are divergences, so `clean` stays `false` — **this must be
asserted by test**, because the tempting simplification ("a transient error
isn't a finding, drop it") turns a total RPC outage into a clean bill of
health. That would be strictly worse than today's noisy mislabelling.

`accountsRead` in `recordRun` must also count only positions actually
snapshotted, so run history shows the coverage gap.

### 2.4 Retry policy

| Parameter | Value | Reason |
|---|---|---|
| Attempts | 3 | covers a single node hiccup, not an outage |
| Backoff | 250 ms, 1 s | bounded; the sweep has a 15-minute budget |
| Retried | `TransientChainError` only | a decoder failure is deterministic; retrying it is pure latency |
| Jitter | ±20% | avoids a synchronised retry storm across positions |
| Not retried | the whole sweep | a fresh sweep is the retry at run level |

### 2.5 Backward compatibility

| Consumer | Impact |
|---|---|
| `ChainReader` implementors | **None required.** A reader that throws a plain `Error` is classified as corrupt — the conservative default: noisy, never silent. |
| `RpcChainReader` | changed internally; same public shape |
| Existing `UNDECODABLE` consumers | unchanged; the code still exists and still means malformed data |
| HTTP API | two new `code` values; additive |
| Database | none |
| **An existing test** | `'FINDING: a transient RPC failure is reported as a corrupt account'` **asserts today's wrong behaviour on purpose.** It must be rewritten in the same commit, and that is the mechanism working: the fix cannot land silently. |

### 2.6 Tests required

| # | Test | Asserts |
|---|---|---|
| 1 | reader throws `TransientChainError` for one position | `CHAIN_READ_FAILED` / MEDIUM / RETRY; **no** `UNDECODABLE` |
| 2 | reader throws a plain `Error` | still `UNDECODABLE` / HIGH / QUARANTINE — the conservative default is preserved |
| 3 | malformed position bytes | still `UNDECODABLE`; a decoder failure is never transient |
| 4 | one transient failure among several positions | the other positions are still reconciled; the sweep is not abandoned |
| 5 | **`clean` is `false` when any position was unread** | §2.3's invariant |
| 6 | `accountsRead` excludes unread positions | coverage is visible in run history |
| 7 | transient on the **first two** attempts, success on the third | retried, reconciled, **no finding emitted** |
| 8 | every position transient | one `CHAIN_UNAVAILABLE` / HIGH, **not** N findings |
| 9 | `CHAIN_READ_FAILED` plans no repair | a position we did not read must never be "corrected" |
| 10 | HTTP 503, a JSON-RPC error object, and a network rejection | all three produce `TransientChainError` |

Test 9 is a financial guard: repairing the index to match a position whose
chain state was never read would write a guess into the database.

### 2.7 Operational behaviour

| Condition | Severity | Routing |
|---|---|---|
| 1–3 positions unread after retries | MEDIUM / RETRY | run log; no page. Next sweep is the retry. |
| >10% unread, or >3 | `CHAIN_UNAVAILABLE`, HIGH | **one** alert: *"the chain could not be read"* — an infrastructure page, not a custody page |
| Unread for 3 consecutive sweeps (~45 min) | escalates | the same position unread repeatedly stops being transient; `0008` re-arms it |
| Genuinely corrupt bytes | HIGH / QUARANTINE | unchanged |

**The alert text must distinguish the two cases in its first line**, because
the two responses are completely different: one is "check the RPC endpoint",
the other is "a user's position may be unredeemable".

---

## 3. Sequencing and approval

| | DET-1 | DET-2 |
|---|---|---|
| Breaking interface change | **Yes** | No |
| Rewrites an existing test that asserts current behaviour | No | **Yes** |
| Adds a divergence code | 1 | 2 |
| Blocked by F-10? | No | No |
| Needs its own approval | **Yes** | **Yes** |

Neither depends on the other and neither depends on F-10 or on Design B, so
either can proceed independently of the critical path. **DET-2 first** is
recommended: it is non-breaking, and it removes alert noise that would
otherwise obscure DET-1's new CRITICAL finding if both landed together.

```
DET-1  [ ] APPROVED as proposed   [ ] APPROVED with changes   [ ] DECLINED
DET-2  [ ] APPROVED as proposed   [ ] APPROVED with changes   [ ] DECLINED

Authorised by: ____________________   Date: __________
```
