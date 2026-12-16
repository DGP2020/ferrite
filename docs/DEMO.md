# Ferrite Walkthrough & Demo Commands (Offline Replay Mode)

> [!IMPORTANT]
> **Attribution Notice ("Do Not Oversell" Rule)**:
> In `--provider replay` mode, translations are human-written reference Rust loaded from `fixtures/replay/<fn_name>.rs.md`, **not** live LLM output. The C analyzer, `syn` AST contract & zero-`unsafe` validator, guard-paged C shim & harness generator, compiler, tri-binary triage, L3 stateful ring-buffer demo, and L4 hybrid C+Rust integration runner all execute **for real**.

---

## Overview

| Scene | Focus | Key Verdict / Level |
| :--- | :--- | :--- |
| **1. Clean L2 Migration & HTML Dashboard** | Run Ferrite on `fixtures/clamp` with 10,012 differential executions and inspect `dashboard.html`. | `Equivalent` (`L2`) |
| **2. L4 Hybrid C+Rust Integration** | Run `ferrite integrate` on `bench/lib_checksum` (`adler32_step`, `crc32_byte`, `crc32_buf`) against `test_checksum.c`. | `Equivalent` (`L4`) |
| **3. Divergence Detection & Repair Loop** | Watch `Verifier` catch a semantic mismatch and `Translator::translate_and_verify` repair it via multi-attempt replay. | `Diverged` $\rightarrow$ `Equivalent` |
| **4. Surfacing Planted C Latent Bugs** | Run `ferrite bench` across 34 functions to see all 4 planted C defects triaged via real execution without bug comments. | `CLatentBug` |
| **5. L3 Stateful Ring-Buffer Fuzzing** | Run `StatefulVerifier` across 2,000 randomized `Push`/`Pop`/`Len`/`IsEmpty`/`Clear` operations + fault injection. | `Equivalent` (`L3`) |

---

## Step-by-Step Commands

### Scene 1: Clean Migration & HTML Dashboard

```powershell
cargo run -- --source-dir fixtures/clamp --provider replay --work-dir ferrite-out
```
- **`[Analyze]`**: Extracts `clamp` and derives `pub fn clamp(val: i32, min: i32, max: i32) -> i32`.
- **`[Translate & Verify]`**: Loads `fixtures/replay/clamp.rs.md`, enforces `syn` contract + `0 unsafe` policy, compiles with `rustc`, and runs 10,012 differential executions (`[ L2 VERIFIED ]`).
- Inspect `ferrite-out/dashboard.html` in a browser.

### Scene 2: L4 Hybrid Build Verification (`bench/lib_checksum`)

```powershell
cargo run -- integrate --lib-dir bench/lib_checksum --provider replay --work-dir ferrite-out
```
Or via the automated integration test:
```powershell
cargo test --test lib_checksum_test -- --nocapture
```
Ferrite generates `ferrite_adler32_step`, `ferrite_crc32_byte`, and `ferrite_crc32_buf` C delegation shims + `extern "C"` Rust exports, links them with `test_checksum.c`, and runs the RFC 1950 and IEEE 802.3 checks (`L4`).

### Scene 3: Divergence Detection & Multi-Attempt Repair

```powershell
cargo test --test verify_test verifier_verifies_two_arg_scalar_and_detects_divergence -- --nocapture
cargo test --test provider_test test_translator_rejects_unsafe_and_contract_mismatch_and_repairs_divergence -- --nocapture
```
Demonstrates:
- Rejection of `unsafe` blocks and mismatched signatures before compilation.
- Catching `a.wrapping_sub(b)` vs `a + b` as `VerdictKind::Diverged`.
- Repairing a diverging `.attempt1.rs.md` translation into a passing `.rs.md` translation using `CascadePolicy` and `ReplayProvider`.

### Scene 4: 34-Function Benchmark & Planted C Latent Bugs

```powershell
cargo run -- bench --manifest bench/manifest.toml --provider replay --work-dir ferrite-out
```
- Runs all 34 functions in `bench/manifest.toml` using human-written reference fixtures.
- Surfacing of all 4 planted C defects (`bug_off_by_one_read`, `bug_signed_overflow_abs`, `bug_oob_write_reset`, `bug_empty_slice_head`) via OS guard-page faults and `-ftrapv` / ASan+UBSan in Tri-Binary Triage (`34/34` verdict match).
- Writes `ferrite-out/bench-results.json`.

### Scene 5: L3 Stateful Sequence Fuzzing

```powershell
cargo test --test stateful_test -- --nocapture
```
Exercises `StatefulVerifier::verify_ringbuffer_l3` across 2,000 operations on `CRingBuf` vs `RustRingBuf`, plus mutation fault injection verifying `Diverged` detection.

### Switching to a Plain-HTTP Local OpenAI-Compatible Server

```powershell
$env:FERRITE_PROVIDER = "openai"
$env:FERRITE_API_BASE = "http://127.0.0.1:8000/v1"
$env:FERRITE_API_KEY  = "local-dev-key"
$env:FERRITE_MODEL    = "nvidia/Llama-3.3-Nemotron-Super-49B-v1"

cargo run -- --source-dir fixtures/clamp --provider openai
```
*(Note: `OpenAiCompatProvider` speaks plain HTTP without built-in TLS; use a local TLS proxy if connecting to a remote HTTPS API.)*
