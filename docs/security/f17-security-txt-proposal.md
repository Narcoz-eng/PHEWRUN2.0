# F-17 — `security_txt` Proposal

**Prepared 2026-12-05.** Not applied. Applying it changes the artifact and
requires owner-supplied contact details that **do not exist anywhere in this
repository**.

---

## 1. What F-17 is, and why it is not cosmetic

There is no in-program contact for a researcher who finds a vulnerability.
`solana-security-txt` embeds a plain-text block in the program's ELF, so anyone
holding the program ID can recover a disclosure channel from the deployed bytes
alone — without a website, a Twitter account, or knowing who wrote it.

The practical consequence of its absence, stated in `closure-phase-report.md`:
**the first notification is the exploit.** A researcher who finds a stranding
bug in a custody program has no way to tell anyone, so the incentive points
toward disclosing publicly or not at all.

Severity remains **LOW** — it prevents nothing and enables nothing. It is
cheap, and it is the only control here that works *after* something has already
gone wrong.

---

## 2. Supply chain: nothing new is added

`solana-security-txt` **1.1.3** is **already in `Cargo.lock`**, pulled in by
`spl-token-2022` (both 6.0.0 and 7.0.0 are in the graph), checksum
`c94a02d486b28f219a4f8f5d7dd93cbfbb93c9f466cb7871c22e50cd5ae9a7a2`, and already
present in the local cargo cache.

So promoting it to a direct dependency adds **zero new crates, zero new
checksums and zero new audit surface**. `cargo-deny` has already been passing
over it every run. That is unusual for a new dependency and worth stating
plainly, because "add a dependency to a custody program" would otherwise
deserve much more scepticism than this change does.

---

## 3. Required and optional fields

From the crate's macro contract. **Required:**

| Field | Meaning | Status |
|---|---|---|
| `name` | human-readable project name | **known** — "Phew Run" |
| `project_url` | canonical homepage | ❌ **owner must supply** |
| `contacts` | comma-separated, each `type:value` | ❌ **owner must supply** |
| `policy` | URL or inline disclosure policy | ❌ **owner must supply or authorize inline text** |

**Optional, and worth filling because we can prove them:**

| Field | Proposed value | Why |
|---|---|---|
| `preferred_languages` | `en` | accurate |
| `source_code` | repository URL | ❌ owner must supply |
| `source_release` | git tag | needs a tag; none exists |
| `source_revision` | the commit the artifact was built from | **we have this** — it makes the artifact self-identifying |
| `auditors` | — | **must stay empty.** No external audit has happened (level G does not exist). Naming an auditor here would be a false claim embedded in the binary. |
| `encryption` | PGP key | optional; omit unless the owner has one |

### 3.1 `contacts` format

Each entry is `type:value`, comma-separated. Supported types include `email`,
`link`, `discord`, `telegram`, `twitter`, `other`. At least one must be a
channel somebody actually monitors.

**I have not filled this in, and will not.** The only contact information
available to me is the repository owner's personal git identity, which is
private data that appeared in my environment, not a published security contact.
Embedding a personal email address into a deployed binary — permanently, for
every observer, forever — is a decision only the owner can make, and almost
certainly the wrong default. A dedicated address or a form URL is the normal
answer.

---

## 4. The proposed patch

Not applied. Review, fill the four placeholders, then authorize.

### 4.1 `programs/phew-lock/Cargo.toml`

```toml
[dependencies]
solana-security-txt = "=1.1.3"   # already in Cargo.lock via spl-token-2022
```

Pinned with `=`, matching the `mpl-core` convention in this file: the embedded
text is part of the deployable artifact, so its generator should not float.

### 4.2 `programs/phew-lock/src/lib.rs`, after `declare_id!`

```rust
// Embedded disclosure contact (F-17). Gated on `not(feature =
// "no-entrypoint")` so the block is present in the deployable artifact and
// absent when this crate is consumed as a library for CPI, which is the
// crate's documented usage pattern.
#[cfg(not(feature = "no-entrypoint"))]
solana_security_txt::security_txt! {
    name: "Phew Run",
    project_url: "<OWNER TO SUPPLY>",
    contacts: "<OWNER TO SUPPLY, e.g. email:security@example.com>",
    policy: "<OWNER TO SUPPLY>",
    preferred_languages: "en",
    source_code: "<OWNER TO SUPPLY>",
    source_revision: "<the commit the approved artifact is built from>"
    // auditors: deliberately omitted. No external audit has been performed.
}
```

### 4.3 Also recommended: a repository `SECURITY.md`

There is none. `security_txt`'s `policy` field should point at something, and a
`SECURITY.md` is where a researcher looks first. It costs nothing, does not
touch the artifact, and can be written before any of the above — but it still
needs the same contact decision.

---

## 5. Consequences of applying it

| Effect | Detail |
|---|---|
| **Artifact hash changes** | Certain. `ec991eb9…` would be superseded and need a fresh two-build reproducibility check and a new approval. |
| **Size increases** | By roughly the length of the embedded strings. |
| **Level F must be re-run** | The adversarial suite would otherwise have run against a different binary. |
| **`source_revision` is self-referential** | The commit recording the artifact cannot be the commit the artifact was built from, unless the field is filled in a commit that is then rebuilt. Simplest resolution: fill it with the commit that introduces the block, build, and record *that* hash — the field then names the source of the bytes containing it. |
| **Permanent and public** | Whatever goes in `contacts` is in the deployed bytes forever and cannot be edited without an upgrade. This is the reason not to put a personal address there. |

---

## 6. Recommendation

1. **Do not apply now.** Bundle it with F-15 §2.2 in one deliberate rebuild
   *after* level F and artifact approval, so the binary is re-opened once
   rather than three times.
2. **Owner supplies four values**: `project_url`, `contacts`, `policy`,
   `source_code`. I will not invent or infer any of them.
3. **Write `SECURITY.md` first** — it is free, it does not touch the artifact,
   and it is what `policy` should point at.
4. **`auditors` stays empty** until a real audit exists.

## 7. F-17 status

**`OPEN`, assessed, prepared, not applied.** Blocked on owner-supplied contact
details — not on effort, and not on anything technical.
