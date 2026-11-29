# Implementation Audit

**Date:** 2026-11-27 · **Method:** file-by-file inspection of the working tree, not recollection.

---

## 0. Headline

> **Nothing in Phew Run is connected to anything else.**
> There is no Anchor program that moves a token, no backend process that can
> serve a request, and no frontend code that can reach a wallet or an RPC.

What exists is a well-specified design, two validated proofs of concept, and a
set of pure, tested library functions. That is genuine and reusable work — but
measured against "a user can lock tokens and redeem them", the product is at
**0 % of the end-to-end journey**.

Three specific facts, each verified by grep rather than memory:

| Claim | Evidence |
|---|---|
| The program cannot custody anything | `phew-core-poc/src/lib.rs` exposes exactly 2 instructions, `bind_position` and `redeem`. **Zero token transfers, zero vault accounts, zero Metaplex Core CPI.** `redeem` flips a status field and moves no value. |
| The backend cannot serve a request | No `fastify`, no route, no `drizzle()` client, no `postgres()` connection, no RPC client anywhere under `backend/src`. There is no process to start. |
| The frontend cannot reach the chain | `design/app/index.html`: `fetch(` ×0, `WebSocket` ×0, `@solana` ×0, `signTransaction` ×0. Every number on screen is a literal in the file. |

This report exists so that nobody — including me in a later session — mistakes
the finished-looking prototype for a working product.

---

## 0a. Classification summary

Six levels, as mandated. **Nothing in this repository is above level 4, and only
five modules reach it.**

| Level | Meaning | Count | Components |
|---|---|---|---|
| **1 · NOT IMPLEMENTED** | No code exists | **24** | `phew_lock`, `phew_registry`, `phew_market`, vault custody, Core mint CPI, T2022 allow-list, VRF, CLMM adapter, CPMM adapter, apply layer, stream adapter, reconciler, HTTP API, SIWS auth, tx-builder, workers, wallet connect, tx signing, API binding, Next.js app, marketplace settlement, collection publication, notifications, admin services |
| **2 · PARTIALLY IMPLEMENTED** | Some code, major gaps | **2** | PoC-1 program (2 instructions, no custody); collection registry (tables only, no writer) |
| **3 · IMPLEMENTED BUT NOT VERIFIED** | Code exists, never executed | **2** | DB schema + 3 migrations (never run against Postgres); frontend visual system (no data layer) |
| **4 · IMPLEMENTED AND LOCALLY TESTED** | Executed, with passing tests | **5** | `domain/state`, `domain/money`, `domain/xp`, `ingest/{watermark,project,reader}`, PFP rarity engine |
| **5 · VERIFIED ON DEVNET** | — | **0** | nothing has touched a cluster |
| **6 · READY FOR INDEPENDENT REVIEW** | — | **0** | — |

**Evidence for level 5 being zero:** no keypair, no cluster config, no deploy
script, and no program ID other than the Anchor example placeholder
`Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS` in the PoC.

## 1. Status of every component

Using the brief's own ladder: **Designed → Implemented → Locally tested → Devnet verified → Security reviewed → Production ready.**

### Smart contracts

| Component | Status | Reality |
|---|---|---|
| `phew_lock` program | **Designed** | Does not exist. The PoC is a different, far smaller thing. |
| `phew_registry` | **Designed** | Does not exist. |
| `phew_market` | **Designed** | Does not exist. |
| Core ownership verification | **Locally tested (compile only)** | `Account<'info, BaseAssetV1>` type-checks and builds to a 227 KB `.so`. **Never executed.** The real question — does `BaseAssetV1` deserialise correctly for plugin-bearing assets — is unanswered. |
| Token transfer / vault custody | **Not started** | No `token::transfer_checked`, no vault PDA, no ATA handling. |
| Core NFT minting | **Not started** | No `CreateV2CpiBuilder` call anywhere. |
| Token-2022 allow-list | **Designed** | Specified in blueprint §G.2. No code. |
| Rarity / VRF on-chain | **Designed** | No ORAO integration. |
| Raydium CLMM adapter | **Designed** | No code. PoC-3 (PDA-owned ATA collecting fees) never run. |

### Backend

| Component | Status | Reality |
|---|---|---|
| Domain logic (`state`, `money`, `xp`) | **Locally tested** | 44 tests. Pure, correct, genuinely reusable. |
| Ingest pure core (`watermark`, `project`, `reader`) | **Locally tested** | 50 tests. Pure, correct, genuinely reusable. |
| DB schema (Drizzle) | **Implemented, never executed** | 27 tables, 3 migrations generated. **Never run against a Postgres.** `0002_hardening.sql` is hand-written and unverified — partitioning, triggers and the `INCLUDE` index could all fail on first apply. |
| Apply layer (projections → DB) | **Not started** | The pure projectors have no caller. |
| Stream adapter (Geyser/WS) | **Not started** | |
| Reconciler | **Designed** | |
| HTTP API | **Designed** (416-line spec) | **Zero endpoints exist.** |
| Wallet auth (SIWS) | **Designed** | No code. |
| tx-builder | **Designed** | No code. This is what the frontend needs most. |
| Workers / queues | **Designed** | No code. |

### Frontend

| Component | Status | Reality |
|---|---|---|
| Visual design system | **Implemented** | Coherent, reviewed, approved. Real asset. |
| All 13 screens | **Visual prototype only** | Navigable, with realistic states. Zero data layer. |
| Wallet connection | **Not started** | The modal is cosmetic and says so. |
| Transaction signing | **Not started** | |
| Any API binding | **Not started** | |
| Framework | **Not started** | One 1,485-line static HTML file. **Not a Next.js app**, contrary to the stack decision in blueprint §F.4. |

### PFP / rarity

| Component | Status | Reality |
|---|---|---|
| Rarity engine + odds | **Locally tested** | χ² validated across 4 tiers over 160k draws. Strongest piece of work in the repo. |
| Trait composition + uniqueness | **Locally tested** | 1,200 generated, 0 duplicates. |
| VRF integration | **Not started** | `--vrf` is a hex stand-in. ORAO never called. |
| Collection registry (DB) | **Implemented, never executed** | Tables exist; nothing writes to them. |
| Production artwork | **Not started** | Procedural placeholders, labelled as such. |

---

## 2. Contradictions against approved decisions

Four, all introduced by me.

**C-1 · Frontend is not the approved stack.** Blueprint §F.4 chose Next.js + React + TypeScript. What exists is a single static HTML file with inline vanilla JS. It was the right vehicle for design review and the wrong one for a product. **Correction: the design must be ported to the Next.js app; the HTML becomes a visual reference, not the codebase.** This is not a rewrite of the *design*, but it is a rewrite of the *code*.

**C-2 · Anchor version drift.** `anchor-cli 0.31.2` is installed and the PoC builds against it. `@coral-xyz/anchor` 0.32.1 is current, and mpl-core documents support for 0.32.x. **Decision needed before writing the real program** — changing it afterwards means re-auditing.

**C-3 · `tsgo` referenced, `tsc` installed.** `package.json` called a binary that TypeScript 7.0.2 did not install under that name. Already corrected to `tsc`; noting it because it means `npm run check` had never been executed end-to-end before today.

**C-4 · Documented capacity targets are unmeasured.** "p95 < 8 ms", "2,000 req/s" appear in `04-database-schema.md` and `03-backend-services.md` as targets. No load test exists. They should read *target*, not *characteristic*, until measured.

---

## 3. What is broken

| # | Problem | Severity |
|---|---|---|
| B-1 | `0002_hardening.sql` has never been executed. Partitioned-table syntax, the `positions_guard` trigger, the `ensure_chain_events_partition` function and the `INCLUDE` index are all unverified. | **High** — first `migrate` may fail |
| B-2 | PoC-1 answers the wrong question. Compilation proves the types resolve; it does not prove `BaseAssetV1` deserialises correctly for plugin-bearing assets. **Risk R1 is still fully open.** | **Critical** |
| B-3 | No `.env.example`, no local Postgres/Redis compose file. A new engineer cannot start anything. | Medium |
| B-4 | `design/concepts/` holds 5 superseded prototypes (~2,700 lines) that no longer reflect the product. | Low — confusing |

---

## 4. What needs a PoC before implementation

Unchanged from `docs/phase-1/01-poc-results.md`, and still all open:

| PoC | Question | Blocks |
|---|---|---|
| **PoC-1 (runtime)** | Does `BaseAssetV1` deserialise correctly and totally for plugin-bearing assets? | **The entire ownership model.** Must be answered before `phew_lock` is written. |
| PoC-A | Can token transfer + position init + Core mint fit atomically in one tx under 200k CU? | Lock workflow design |
| PoC-3 | Can a PDA-owned ATA holding a CLMM position NFT CPI `decrease_liquidity(0)` and receive fees? | The whole LP product |
| PoC-5 | Can a Core asset's collection change post-creation? | House → Project migration |
| PoC-8 | Are ME/Tensor Core listings escrow- or delegate-based? | Severity of R13 |

---

## 5. The critical path

Everything the brief asks for in Phases 3–10 depends on one artefact that does not exist.

```mermaid
flowchart LR
  P1["PoC-1 runtime<br/>Core ownership"] --> PROG["phew_lock program<br/>vault · position · Core mint · redeem"]
  PROG --> IDL["IDL + TS client"]
  IDL --> TXB["tx-builder"]
  IDL --> DEC["event decoder"]
  DEC --> APPLY["apply layer"] --> DB[("Postgres<br/>migrations applied")]
  DB --> API["HTTP API"]
  TXB --> API
  API --> FE["Next.js app<br/>+ wallet adapter"]
  FE --> E2E["end-to-end journey"]
  PROG --> E2E
```

**Nothing downstream of `phew_lock` can be honestly built before it exists.** Writing wallet integration now would mean wiring buttons to instructions that have no implementation — precisely the fake functionality the brief forbids.

### Honest scope estimate

The brief asks for the complete product. For a competent team:

| Milestone | Effort |
|---|---|
| M1 `phew_lock`: vault, position, Core mint, redeem + tests | 3–4 weeks |
| M2 Backend IO: apply layer, migrations applied, indexer against local validator | 2–3 weeks |
| M3 API + tx-builder | 2–3 weeks |
| M4 Next.js port + wallet + signing | 4–5 weeks |
| M5 Marketplace program + escrow | 3 weeks |
| M6 Collections, VRF, rarity on-chain | 3 weeks |
| M7 LP / CLMM adapter | 4 weeks |
| M8 E2E, load, security review | 4 weeks |
| **Total to the journey described** | **~6 months**, before audit |

I will not pretend otherwise, and I will not produce a frontend that *looks* like it does these things.

---

## 6. What must not be rewritten

Working, tested, and worth preserving exactly as-is:

- `backend/src/domain/*` — 44 tests. The authority on state, par and XP.
- `backend/src/modules/ingest/{watermark,project,reader}.ts` — 50 tests. Pure, correct.
- `backend/src/db/schema/*` — mirrors the approved spec; needs executing, not redesigning.
- `poc/poc-05-pfp-rarity/*` — statistically validated. Reuse as the generation service.
- `docs/00-master-blueprint.md` and `docs/architecture/*` — the approved design.
- `design/app/index.html` — the approved **visual reference** for the port.

---

## 7. Recommended immediate sequence

1. **Resolve C-2** (Anchor 0.31 vs 0.32) — one decision, blocks M1.
2. **Run PoC-1 for real** against a local validator with plugin-bearing Core assets. If it fails, the ownership model changes and M1's design changes with it.
3. **Apply the three migrations** to a real Postgres and fix `0002`. Cheap, and removes B-1.
4. **Write `phew_lock`** — vault custody, `LockPosition`, atomic Core mint, `redeem`, `finalize_nft`, T2022 allow-list, with the full T1–T18 matrix.
5. Only then build upward.

Steps 2 and 3 need a local validator and a Postgres. Step 4 is the long pole and the thing everything else waits on.
