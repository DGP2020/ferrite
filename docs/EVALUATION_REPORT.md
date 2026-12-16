# Ferrite Technical Evaluation Report (Offline Replay Mode)

**System**: Ferrite (Execution-Verified C-to-Rust Migration Engine)  
**Mode**: Offline-First Deterministic Verification (`--provider replay`, human-written reference Rust fixtures)  
**Test Suite**: 29 automated tests across 11 integration test binaries (`cargo test`)

---

## Executive Summary

This report documents the empirical results and operational boundaries of Ferrite's deterministic verification engine when evaluated offline in **Replay Mode** (`--provider replay`) against the 34-function Ferrite-Bench Lite manifest (`bench/manifest.toml`), the standalone L3 ring-buffer demo (`tests/stateful_test.rs`), and L4 hybrid C+Rust integration (`ferrite integrate` / `tests/lib_checksum_test.rs`).

> [!IMPORTANT]
> **Replay Mode Scope**:
> No live LLM benchmark sweep has been executed in this repository. All 34 translations in `bench/manifest.toml` are loaded from human-written reference fixtures in `fixtures/replay/*.rs.md`. The evaluation proves the deterministic verification pipeline (`Analyzer`, `Planner`, `syn` contract & zero-`unsafe` validation, `rustc` compile gate, guard-paged differential runner, tri-binary triage, L3 ring-buffer verifier, and L4 hybrid builder).

| Area | Verified Result | Key Evidence / Command |
| :--- | :--- | :--- |
| **1. Clean Reference Conversions (`L2`)** | **30 / 30 `Equivalent`** | `cargo run -- bench --manifest bench/manifest.toml --provider replay` (`300,360` clean differential executions; `10,012` per clean function). |
| **2. Hybrid Library Integration (`L4`)** | **3 / 3 `L4` (`lib_checksum`)** | `cargo run -- integrate --lib-dir bench/lib_checksum --provider replay` and `tests/lib_checksum_test.rs` pass `test_checksum.c` against `ferrite_<name>` shims. |
| **3. Stateful Ring-Buffer Demo (`L3`)** | **2,000 ops + Fault Injection** | `tests/stateful_test.rs` verifies 2,000 `Push`/`Pop`/`Len`/`IsEmpty`/`Clear` ops on `CRingBuf` vs `RustRingBuf` and catches injected state drift. |
| **4. Planted C Latent Bug Triage** | **4 / 4 `CLatentBug`** | Tri-binary triage exposes all 4 planted defects in `bench/planted_bugs/bugs.c` (12 executions to trigger across the 4 bugs; verified without bug comments in `tests/verify_test.rs`). |
| **5. Safety & Repair Enforcement** | **29 / 29 Tests Pass** | `tests/provider_test.rs` verifies `unsafe` AST rejection, signature contract mismatch rejection, and multi-attempt repair loop via `CascadePolicy` + `ReplayProvider`. |

---

## 1. Clean Conversions Across Tiers (30 Functions)

Ferrite validates translations by compiling the C function into a guard-paged shim, compiling the candidate Rust translation with `rustc` after `syn` AST checks, linking both into a unified differential binary, and running 10,012 deterministic boundary and PRNG inputs.

### 1.1 Suite Breakdown (30 Clean Functions)
- **Tier 1 Scalars (`tier1_scalars`)**: 9 functions (`clamp_i32`, `abs_diff_i32`, `max3_i32`, `min3_i32`, `saturating_add_u32`, `popcount_u32`, `gcd_u32`, `is_leap_year`, `signum_i32`)
- **Tier 1 Strings (`tier1_strings`)**: 3 functions (`cstr_len_bounded`, `count_char_ascii`, `is_ascii_digits`)
- **Tier 2 Buffers (`tier2_buffers`)**: 7 functions (`sum_bytes`, `xor_checksum`, `find_first_zero`, `count_nonzero`, `fnv1a_hash32`, `djb2_hash`, `reverse_bytes_in_place`)
- **Tier 2 Parsers (`tier2_parsers`)**: 3 functions (`parse_u16_dec`, `hex_nibble`, `count_kv_lines`)
- **Tier 3 Stateful Helpers (`tier3_stateful`)**: 5 functions (`ringbuf_next_idx`, `ringbuf_used`, `stack_can_push`, `ema_step_u32`, `token_bucket_step`)
- **Real Library (`lib_checksum`)**: 3 functions (`adler32_step`, `crc32_byte`, `crc32_buf` — `L2` in `ferrite bench`, promoted to `L4` via `ferrite integrate`)

### 1.2 Representative Examples

#### Example 1: Bounded Buffer Checksum (`sum_bytes`)
* **Input C Code** (`bench/tier2/buffers.c`):
  ```c
  uint32_t sum_bytes(const uint8_t *buf, size_t len) {
      uint32_t sum = 0;
      for (size_t i = 0; i < len; i++) {
          sum += buf[i];
      }
      return sum;
  }
  ```
* **Extracted Rust Signature Contract**: `pub fn sum_bytes(buf: &[u8]) -> u32`
* **Reference Safe Rust** (`fixtures/replay/sum_bytes.rs.md`):
  ```rust
  pub fn sum_bytes(buf: &[u8]) -> u32 {
      buf.iter().fold(0u32, |acc, &b| acc.wrapping_add(b as u32))
  }
  ```
* **Outcome**: `10,012` differential executions, 0 mismatches, 0 unsafe lines $\rightarrow$ **`Equivalent` (`L2`)**.

#### Example 2: Character Parsing (`hex_nibble`)
* **Input C Code** (`bench/tier2/parsers.c`):
  ```c
  int hex_nibble(int c) {
      if (c >= '0' && c <= '9') return c - '0';
      if (c >= 'a' && c <= 'f') return c - 'a' + 10;
      if (c >= 'A' && c <= 'F') return c - 'A' + 10;
      return -1;
  }
  ```
* **Extracted Rust Signature Contract**: `pub fn hex_nibble(c: i32) -> i32`
* **Reference Safe Rust** (`fixtures/replay/hex_nibble.rs.md`):
  ```rust
  pub fn hex_nibble(c: i32) -> i32 {
      if c >= b'0' as i32 && c <= b'9' as i32 {
          c - b'0' as i32
      } else if c >= b'a' as i32 && c <= b'f' as i32 {
          c - b'a' as i32 + 10
      } else if c >= b'A' as i32 && c <= b'F' as i32 {
          c - b'A' as i32 + 10
      } else {
          -1
      }
  }
  ```
* **Outcome**: `10,012` differential executions $\rightarrow$ **`Equivalent` (`L2`)**.

#### Example 3: Real Library Hybrid Integration (`bench/lib_checksum`)
* `adler32_step`, `crc32_byte`, and `crc32_buf` pass `L2` differential verification (`10,012` executions each) and pass `bench/lib_checksum/test_checksum.c` (RFC 1950 `"Wikipedia"` and IEEE 802.3 `"123456789"` test vectors) when linked via generated `ferrite_<name>` C delegation shims and `extern "C"` Rust wrappers $\rightarrow$ **`L4`**.

---

## 2. Detection of Unsafe C & Bad Rust Behavior

### 2.1 Tri-Binary Triage of Planted C Bugs
All 4 planted defects in `bench/planted_bugs/bugs.c` are triaged as `CLatentBug` purely by executing the unified differential runner alongside standalone Rust-only and C-only binaries (compiled with `-fsanitize=address,undefined` on Linux CI/Docker or `-ftrapv` + OS guard pages on Windows MinGW):

| Bug Function | Vulnerable C Behavior | Executions Before Trigger | Observed C Fault Mechanism | Safe Rust Handling |
| :--- | :--- | :---: | :--- | :--- |
| `bug_off_by_one_read` | Loops `i <= len`, reading `buf[len]` | 1 | Guard-page access violation / ASan OOB read | `buf.iter()` stays within slice bounds |
| `bug_signed_overflow_abs` | Negates `INT_MIN` (`-x`) | 9 | `-ftrapv` abort / UBSan signed overflow | `x.saturating_abs()` returns `i32::MAX` |
| `bug_oob_write_reset` | Loops `i <= len`, writing `buf[len] = 0` | 1 | Guard-page access violation / ASan OOB write | `buf.iter_mut()` writes only `0..len` |
| `bug_empty_slice_head` | Reads `buf[len]` when `len == 0` | 1 | Guard-page access violation / ASan OOB read | `buf.first().copied().unwrap_or(0)` |

`tests/verify_test.rs::verifier_triages_c_latent_bugs_without_bug_comments` confirms all 4 classifications succeed with all source comments stripped.

### 2.2 AST Safety, Signature Contracts, and Divergence Detection
- **Zero-`unsafe` AST Policy (`src/translate.rs`)**: `validate_rust_contract` rejects any candidate containing `unsafe` functions or blocks before compilation (`tests/provider_test.rs`).
- **Signature Contract Check (`src/translate.rs`)**: Rejects candidates whose `pub` visibility, parameter types, or return type differ from `unit.rust_contract_sig` (`tests/provider_test.rs`).
- **Semantic Divergence & Repair (`src/verify.rs`, `src/translate.rs`)**: Catching `a.wrapping_sub(b)` vs `a + b` returns `VerdictKind::Diverged` (`tests/verify_test.rs`), and `Translator::translate_and_verify` retries with counterexample feedback (`tests/provider_test.rs`).

---

## 3. Ferrite-Bench Lite Results (`ferrite-out/bench-results.json`)

* **Provider Mode**: `replay` (human-written reference fixtures)
* **Total Functions Evaluated**: `34`
* **Total Measured Differential Executions**: `300,372` (`30 × 10,012 + 1 + 9 + 1 + 1`)
* **Compile Rate (`L0`)**: `34 / 34` (`100.0%`)
* **Clean Equivalence (`L2`)**: `30 / 30` (`100.0%`)
* **Latent C Bugs Triaged (`CLatentBug`)**: `4 / 4`
* **Expected vs. Actual Verdict Match**: `34 / 34` (`100.0%`)
* **Coverage & Miri Fields**: `null` / `N/A` (not measured in v0.1)

| Function Name | Library Group | Tier | Actual Verdict | Executions | Unsafe Lines | Assurance |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: |
| `clamp_i32` | `tier1_scalars` | 1 | `Equivalent` | 10,012 | 0 | `L2` |
| `abs_diff_i32` | `tier1_scalars` | 1 | `Equivalent` | 10,012 | 0 | `L2` |
| `max3_i32` | `tier1_scalars` | 1 | `Equivalent` | 10,012 | 0 | `L2` |
| `min3_i32` | `tier1_scalars` | 1 | `Equivalent` | 10,012 | 0 | `L2` |
| `saturating_add_u32` | `tier1_scalars` | 1 | `Equivalent` | 10,012 | 0 | `L2` |
| `popcount_u32` | `tier1_scalars` | 1 | `Equivalent` | 10,012 | 0 | `L2` |
| `gcd_u32` | `tier1_scalars` | 1 | `Equivalent` | 10,012 | 0 | `L2` |
| `is_leap_year` | `tier1_scalars` | 1 | `Equivalent` | 10,012 | 0 | `L2` |
| `signum_i32` | `tier1_scalars` | 1 | `Equivalent` | 10,012 | 0 | `L2` |
| `cstr_len_bounded` | `tier1_strings` | 1 | `Equivalent` | 10,012 | 0 | `L2` |
| `count_char_ascii` | `tier1_strings` | 1 | `Equivalent` | 10,012 | 0 | `L2` |
| `is_ascii_digits` | `tier1_strings` | 1 | `Equivalent` | 10,012 | 0 | `L2` |
| `sum_bytes` | `tier2_buffers` | 2 | `Equivalent` | 10,012 | 0 | `L2` |
| `xor_checksum` | `tier2_buffers` | 2 | `Equivalent` | 10,012 | 0 | `L2` |
| `find_first_zero` | `tier2_buffers` | 2 | `Equivalent` | 10,012 | 0 | `L2` |
| `count_nonzero` | `tier2_buffers` | 2 | `Equivalent` | 10,012 | 0 | `L2` |
| `fnv1a_hash32` | `tier2_buffers` | 2 | `Equivalent` | 10,012 | 0 | `L2` |
| `djb2_hash` | `tier2_buffers` | 2 | `Equivalent` | 10,012 | 0 | `L2` |
| `reverse_bytes_in_place` | `tier2_buffers` | 2 | `Equivalent` | 10,012 | 0 | `L2` |
| `parse_u16_dec` | `tier2_parsers` | 2 | `Equivalent` | 10,012 | 0 | `L2` |
| `hex_nibble` | `tier2_parsers` | 2 | `Equivalent` | 10,012 | 0 | `L2` |
| `count_kv_lines` | `tier2_parsers` | 2 | `Equivalent` | 10,012 | 0 | `L2` |
| `ringbuf_next_idx` | `tier3_stateful` | 3 | `Equivalent` | 10,012 | 0 | `L2` |
| `ringbuf_used` | `tier3_stateful` | 3 | `Equivalent` | 10,012 | 0 | `L2` |
| `stack_can_push` | `tier3_stateful` | 3 | `Equivalent` | 10,012 | 0 | `L2` |
| `ema_step_u32` | `tier3_stateful` | 3 | `Equivalent` | 10,012 | 0 | `L2` |
| `token_bucket_step` | `tier3_stateful` | 3 | `Equivalent` | 10,012 | 0 | `L2` |
| `bug_off_by_one_read` | `planted_bugs` | 2 | `CLatentBug` | 1 | 0 | `L2` |
| `bug_signed_overflow_abs` | `planted_bugs` | 1 | `CLatentBug` | 9 | 0 | `L2` |
| `bug_oob_write_reset` | `planted_bugs` | 2 | `CLatentBug` | 1 | 0 | `L2` |
| `bug_empty_slice_head` | `planted_bugs` | 2 | `CLatentBug` | 1 | 0 | `L2` |
| `adler32_step` | `lib_checksum` | 2 | `Equivalent` | 10,012 | 0 | `L2` (`L4` via `integrate`) |
| `crc32_byte` | `lib_checksum` | 1 | `Equivalent` | 10,012 | 0 | `L2` (`L4` via `integrate`) |
| `crc32_buf` | `lib_checksum` | 2 | `Equivalent` | 10,012 | 0 | `L2` (`L4` via `integrate`) |

---

## 4. System Limitations & Unimplemented Items

1. **No Live LLM Benchmark Sweep**: Replay Mode (`--provider replay`) serves human-authored reference Rust fixtures. `OpenAiCompatProvider` (`src/provider.rs`) is tested against a local mock HTTP server (`tests/provider_test.rs`) and speaks plain HTTP (`http://`) without built-in TLS.
2. **Phase 1 Signature Scope**: `parse_c_signature` (`src/analyze.rs`) handles scalar primitives, `&[u8]`/`&mut [u8]` buffer+length pairs, and `&str`. Scalar out-pointers, raw pointer returns, structs, unions, and varargs are deferred.
3. **Unimplemented / Deferred Features**: `L1` unit test generation, `L5` formal bounded verification (Kani/KLEE), `PredictivePolicy`, `Idiom Memory`, separate unsafe-lifting passes, code coverage measurement (`gcov`/`llvm-cov`), and `Miri` execution are not implemented in v0.1.
4. **L3 Scope**: `StatefulVerifier` (`src/verify/stateful.rs`) currently verifies a built-in opaque ring-buffer demo (`CRingBuf` vs `RustRingBuf`), rather than arbitrary user-supplied structs.

---

## 5. Reproduction Commands

```powershell
# 1. Lint and run all 29 automated tests
cargo clippy --all-targets -- -D warnings
cargo test

# 2. Run the 34-function Replay Mode benchmark
cargo run -- bench --manifest bench/manifest.toml --provider replay --work-dir ferrite-out

# 3. Run L4 hybrid C+Rust integration on lib_checksum
cargo run -- integrate --lib-dir bench/lib_checksum --provider replay --work-dir ferrite-out

# 4. Run single-function vertical slice and inspect HTML dashboard
cargo run -- --source-dir fixtures/clamp --provider replay --work-dir ferrite-out
```
