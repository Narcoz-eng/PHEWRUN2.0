//! Minimal JSON-RPC client for a local `solana-test-validator`.
//!
//! HTTP/1.1 over `std::net::TcpStream`, one connection per request with
//! `Connection: close` so the response can be read to EOF without parsing
//! chunked transfer encoding. The only endpoint this ever addresses is a
//! plaintext localhost validator, so there is no TLS and no redirect handling,
//! and both absences are deliberate — see Cargo.toml.
//!
//! Everything here reports failure as `Err(String)`. Nothing retries silently:
//! a confirmation wait that times out returns a timeout, it does not return
//! success.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub struct Rpc {
    host: String,
    port: u16,
    /// Monotonic JSON-RPC request id, so a mismatched response is detectable.
    next_id: std::cell::Cell<u64>,
}

/// What `getTransaction` tells us about a landed transaction. This is the
/// structure every piece of validator evidence in `docs/security/` is built
/// from: the signature, the real compute cost, the program's own log lines and
/// the runtime's error, all read back from the cluster rather than asserted.
#[derive(Debug, Clone)]
pub struct TxMeta {
    pub signature: String,
    pub slot: u64,
    pub err: Option<String>,
    pub logs: Vec<String>,
    pub compute_units: Option<u64>,
    pub fee: u64,
}

impl TxMeta {
    pub fn succeeded(&self) -> bool {
        self.err.is_none()
    }

    /// The program's own `consumed N of M compute units` line, for the
    /// outermost invocation. `meta.computeUnitsConsumed` covers the whole
    /// transaction; this covers one program.
    pub fn consumed_by(&self, program_id: &str) -> Option<u64> {
        let mut depth_one_consumed = None;
        for l in &self.logs {
            if let Some(rest) = l.strip_prefix(&format!("Program {program_id} consumed ")) {
                if let Some(n) = rest.split_whitespace().next() {
                    if let Ok(v) = n.parse::<u64>() {
                        // Keep the FIRST match: nested CPI re-entries of the
                        // same program would otherwise overwrite the total.
                        if depth_one_consumed.is_none() {
                            depth_one_consumed = Some(v);
                        }
                    }
                }
            }
        }
        depth_one_consumed
    }
}

impl Rpc {
    /// Build a client from `PHEW_RPC_URL`, defaulting to the test validator's
    /// usual address.
    pub fn from_env() -> Result<Self, String> {
        let url = std::env::var("PHEW_RPC_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:8899".to_string());
        Self::parse(&url)
    }

    pub fn parse(url: &str) -> Result<Self, String> {
        let rest = url
            .strip_prefix("http://")
            .ok_or_else(|| format!("only plaintext http:// is supported, got {url}"))?;
        let rest = rest.trim_end_matches('/');
        let (host, port) = match rest.split_once(':') {
            Some((h, p)) => (
                h.to_string(),
                p.parse::<u16>().map_err(|e| format!("bad port in {url}: {e}"))?,
            ),
            None => (rest.to_string(), 80),
        };
        Ok(Self { host, port, next_id: std::cell::Cell::new(1) })
    }

    pub fn endpoint(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }

    fn post(&self, body: &str) -> Result<String, String> {
        let addr = format!("{}:{}", self.host, self.port);
        let mut s = TcpStream::connect(&addr).map_err(|e| format!("connect {addr}: {e}"))?;
        s.set_read_timeout(Some(Duration::from_secs(30))).ok();
        s.set_write_timeout(Some(Duration::from_secs(30))).ok();

        let req = format!(
            "POST / HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{}",
            self.host,
            body.len(),
            body
        );
        s.write_all(req.as_bytes()).map_err(|e| format!("write: {e}"))?;
        s.flush().ok();

        let mut raw = Vec::new();
        s.read_to_end(&mut raw).map_err(|e| format!("read: {e}"))?;
        let text = String::from_utf8_lossy(&raw).to_string();
        let split = text
            .find("\r\n\r\n")
            .ok_or_else(|| format!("no HTTP header terminator in response: {text:.200}"))?;
        let status = text.lines().next().unwrap_or("").to_string();
        if !status.contains(" 200") {
            return Err(format!("HTTP {status}; body {:.300}", &text[split + 4..]));
        }
        Ok(text[split + 4..].to_string())
    }

    /// One JSON-RPC call. A JSON-RPC `error` member becomes `Err`, so a failed
    /// call can never be mistaken for a successful one with an empty result.
    pub fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let body = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let resp = self.post(&body.to_string())?;
        let v: Value = serde_json::from_str(&resp)
            .map_err(|e| format!("{method}: response is not JSON ({e}): {resp:.300}"))?;
        if let Some(e) = v.get("error") {
            return Err(format!("{method}: rpc error {e}"));
        }
        v.get("result")
            .cloned()
            .ok_or_else(|| format!("{method}: no result member in {resp:.300}"))
    }

    // ───────────────────────────────────────────────────────── cluster facts ──

    pub fn version(&self) -> Result<String, String> {
        let v = self.call("getVersion", json!([]))?;
        Ok(v["solana-core"].as_str().unwrap_or("<unknown>").to_string())
    }

    pub fn slot(&self) -> Result<u64, String> {
        Ok(self.call("getSlot", json!([]))?.as_u64().unwrap_or(0))
    }

    pub fn block_time(&self, slot: u64) -> Result<Option<i64>, String> {
        Ok(self.call("getBlockTime", json!([slot]))?.as_i64())
    }

    pub fn epoch(&self) -> Result<u64, String> {
        Ok(self.call("getEpochInfo", json!([]))?["epoch"].as_u64().unwrap_or(0))
    }

    pub fn latest_blockhash(&self) -> Result<String, String> {
        let v = self.call(
            "getLatestBlockhash",
            json!([{"commitment": "finalized"}]),
        )?;
        v["value"]["blockhash"]
            .as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| "getLatestBlockhash: no blockhash".to_string())
    }

    pub fn rent_exempt_minimum(&self, len: usize) -> Result<u64, String> {
        Ok(self
            .call("getMinimumBalanceForRentExemption", json!([len]))?
            .as_u64()
            .unwrap_or(0))
    }

    // ─────────────────────────────────────────────────────────────── accounts ──

    /// Raw account bytes, or `None` when the account does not exist.
    pub fn account(&self, pubkey: &str) -> Result<Option<(Vec<u8>, String, u64)>, String> {
        let v = self.call(
            "getAccountInfo",
            json!([pubkey, {"encoding": "base64", "commitment": "confirmed"}]),
        )?;
        let val = &v["value"];
        if val.is_null() {
            return Ok(None);
        }
        let b64 = val["data"][0]
            .as_str()
            .ok_or_else(|| format!("getAccountInfo {pubkey}: no base64 data"))?;
        let owner = val["owner"].as_str().unwrap_or("").to_string();
        let lamports = val["lamports"].as_u64().unwrap_or(0);
        Ok(Some((b64_decode(b64)?, owner, lamports)))
    }

    pub fn program_accounts(&self, program_id: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
        let v = self.call(
            "getProgramAccounts",
            json!([program_id, {"encoding": "base64", "commitment": "confirmed"}]),
        )?;
        let arr = v.as_array().cloned().unwrap_or_default();
        let mut out = Vec::new();
        for e in arr {
            let key = e["pubkey"].as_str().unwrap_or("").to_string();
            let b64 = e["account"]["data"][0].as_str().unwrap_or("");
            out.push((key, b64_decode(b64)?));
        }
        Ok(out)
    }

    /// `true` when the account exists, is executable and is owned by a loader.
    pub fn program_is_executable(&self, pubkey: &str) -> Result<bool, String> {
        let v = self.call(
            "getAccountInfo",
            json!([pubkey, {"encoding": "base64", "commitment": "confirmed"}]),
        )?;
        Ok(v["value"]["executable"].as_bool().unwrap_or(false))
    }

    // ───────────────────────────────────────────────────────────── lamports ──

    pub fn balance(&self, pubkey: &str) -> Result<u64, String> {
        Ok(self.call("getBalance", json!([pubkey]))?["value"].as_u64().unwrap_or(0))
    }

    pub fn airdrop(&self, pubkey: &str, lamports: u64) -> Result<String, String> {
        let v = self.call("requestAirdrop", json!([pubkey, lamports]))?;
        v.as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| "requestAirdrop: no signature".to_string())
    }

    // ───────────────────────────────────────────────────────── transactions ──

    /// Submit raw transaction bytes. `skip_preflight` matters: with preflight
    /// on, the RPC node simulates first and refuses to forward a transaction
    /// it expects to fail, which would make a failing transaction never land
    /// and never produce a log. Every negative test here submits with
    /// preflight OFF so the program actually runs and the rejection is the
    /// program's, recorded on chain.
    pub fn send_raw(&self, wire: &[u8], skip_preflight: bool) -> Result<String, String> {
        let v = self.call(
            "sendTransaction",
            json!([
                b64_encode(wire),
                {"encoding": "base64", "skipPreflight": skip_preflight,
                 "preflightCommitment": "confirmed", "maxRetries": 0}
            ]),
        )?;
        v.as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| "sendTransaction: no signature".to_string())
    }

    pub fn simulate_raw(&self, wire: &[u8]) -> Result<(Option<String>, Vec<String>, Option<u64>), String> {
        let v = self.call(
            "simulateTransaction",
            json!([
                b64_encode(wire),
                {"encoding": "base64", "commitment": "confirmed", "sigVerify": false,
                 "replaceRecentBlockhash": true}
            ]),
        )?;
        let val = &v["value"];
        let err = if val["err"].is_null() { None } else { Some(val["err"].to_string()) };
        let logs = val["logs"]
            .as_array()
            .map(|a| a.iter().filter_map(|l| l.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        Ok((err, logs, val["unitsConsumed"].as_u64()))
    }

    /// Poll `getSignatureStatuses` until the signature reaches `confirmed`.
    ///
    /// Returns the status even when the transaction failed — a landed failure
    /// is a result, not an error. `Err` here means the signature never landed
    /// within the deadline, which is reported as a timeout and never as a pass.
    pub fn confirm(&self, sig: &str, timeout: Duration) -> Result<Option<String>, String> {
        let start = Instant::now();
        loop {
            let v = self.call(
                "getSignatureStatuses",
                json!([[sig], {"searchTransactionHistory": true}]),
            )?;
            let st = &v["value"][0];
            if !st.is_null() {
                let conf = st["confirmationStatus"].as_str().unwrap_or("");
                if conf == "confirmed" || conf == "finalized" {
                    return Ok(if st["err"].is_null() {
                        None
                    } else {
                        Some(st["err"].to_string())
                    });
                }
            }
            if start.elapsed() > timeout {
                return Err(format!("{sig}: not confirmed within {:?}", timeout));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// Full metadata for a confirmed signature, including the real compute
    /// units the cluster metered.
    pub fn transaction(&self, sig: &str) -> Result<TxMeta, String> {
        // getTransaction can lag behind getSignatureStatuses by a few hundred
        // milliseconds on a fresh validator; a bounded retry here is reading
        // the same immutable record, not re-running anything.
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let v = self.call(
                "getTransaction",
                json!([sig, {"encoding": "json", "commitment": "confirmed",
                             "maxSupportedTransactionVersion": 0}]),
            )?;
            if !v.is_null() {
                let meta = &v["meta"];
                return Ok(TxMeta {
                    signature: sig.to_string(),
                    slot: v["slot"].as_u64().unwrap_or(0),
                    err: if meta["err"].is_null() { None } else { Some(meta["err"].to_string()) },
                    logs: meta["logMessages"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|l| l.as_str().map(str::to_string)).collect())
                        .unwrap_or_default(),
                    compute_units: meta["computeUnitsConsumed"].as_u64(),
                    fee: meta["fee"].as_u64().unwrap_or(0),
                });
            }
            if Instant::now() > deadline {
                return Err(format!("getTransaction {sig}: still null after 20s"));
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    /// Block until the cluster answers, so a test fails on "no validator"
    /// with that exact message rather than a confusing downstream error.
    pub fn wait_until_up(&self, timeout: Duration) -> Result<String, String> {
        let start = Instant::now();
        loop {
            match self.version() {
                Ok(v) => return Ok(v),
                Err(e) if start.elapsed() > timeout => {
                    return Err(format!(
                        "no validator reachable at {} after {:?}: {e}",
                        self.endpoint(),
                        timeout
                    ))
                }
                Err(_) => std::thread::sleep(Duration::from_millis(500)),
            }
        }
    }
}

// ───────────────────────────────────────────────────────────────── base64 ──
//
// Hand-rolled rather than pulled in as a crate: ~30 lines against a whole
// dependency, in a repo whose supply-chain posture is itself a security
// deliverable. Round-tripped by a unit test at the bottom of this file.

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for c in data.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

pub fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    for ch in s.bytes() {
        if ch == b'=' || ch == b'\n' || ch == b'\r' {
            continue;
        }
        let v = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(format!("invalid base64 byte {ch:#x}")),
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    // The program ID is incidental to these parser fixtures, so it is taken
    // from the crate's one authoritative constant rather than written out
    // again. See docs/security/program-identity.json.
    use crate::enc::LOCK_ID;

    #[test]
    fn base64_round_trips_every_length_to_64() {
        for n in 0..=64usize {
            let data: Vec<u8> = (0..n).map(|i| (i as u8).wrapping_mul(37).wrapping_add(11)).collect();
            let enc = b64_encode(&data);
            let dec = b64_decode(&enc).expect("decode");
            assert_eq!(dec, data, "round-trip failed at length {n}");
        }
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(b64_encode(b""), "");
        assert_eq!(b64_encode(b"f"), "Zg==");
        assert_eq!(b64_encode(b"fo"), "Zm8=");
        assert_eq!(b64_encode(b"foo"), "Zm9v");
        assert_eq!(b64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(b64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(b64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(b64_decode("Zm9vYmFy").unwrap(), b"foobar");
        assert_eq!(b64_decode("AAAA").unwrap(), vec![0, 0, 0]);
    }

    #[test]
    fn base64_rejects_invalid_input() {
        assert!(b64_decode("!!!!").is_err());
    }

    #[test]
    fn rpc_url_parsing() {
        let r = Rpc::parse("http://127.0.0.1:8899").unwrap();
        assert_eq!(r.endpoint(), "http://127.0.0.1:8899");
        let r = Rpc::parse("http://localhost:1234/").unwrap();
        assert_eq!(r.endpoint(), "http://localhost:1234");
        // https is refused rather than silently downgraded.
        assert!(Rpc::parse("https://api.mainnet-beta.solana.com").is_err());
    }

    #[test]
    fn consumed_by_reads_the_outermost_invocation() {
        let m = TxMeta {
            signature: "s".into(),
            slot: 1,
            err: None,
            logs: vec![
                format!("Program {} invoke [1]", LOCK_ID),
                format!("Program {} consumed 61234 of 200000 compute units", LOCK_ID),
                format!("Program {} consumed 99 of 1 compute units", LOCK_ID),
            ],
            compute_units: Some(61234),
            fee: 5000,
        };
        assert_eq!(m.consumed_by(LOCK_ID), Some(61234));
        assert_eq!(m.consumed_by("NoSuchProgram"), None);
    }
}
