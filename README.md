# Ferrite
Read at [dgp2020.github.io](https://dgp2020.github.io/ferrite/ferrite/index.html)
Execution-verified C-to-Rust migration engine and differential verification harness.

Ferrite translates C functions into safe Rust (checked via `syn` AST policy and `rustc`), compiles both the original C and the Rust translation into a unified differential runner, and triages discrepancies via tri-binary execution (Unified differential binary, standalone C-only binary under ASan/UBSan or `-ftrapv` + OS guard pages, and standalone Rust-only binary).

> [!IMPORTANT]
> **Replay Mode vs. Live Model Mode (ADR 0011)**:
> By default (`--provider replay`), Ferrite loads **human-written reference Rust translations** from `fixtures/replay/<fn_name>.rs.md` so the analyzer, `syn` AST contract enforcement, differential verifier, tri-binary triage, L3 ring-buffer demo, and L4 hybrid C+Rust integration can be evaluated 100% deterministically and offline without API keys. **No live LLM benchmark sweep has been run in this repository**; replay benchmark numbers measure the deterministic verification engine on human-written reference translations. To connect a local plain-HTTP OpenAI-compatible LLM server, pass `--provider openai` (or set `FERRITE_PROVIDER=openai`).

[![Rust CI](https://github.com/DGP2020/ferrite/actions/workflows/ci.yml/badge.svg)](https://github.com/DGP2020/ferrite/actions/workflows/ci.yml)
[![Deploy docs](https://github.com/DGP2020/ferrite/actions/workflows/docs.yml/badge.svg?branch=main)](https://github.com/DGP2020/ferrite/actions/workflows/docs.yml)

## Non-goal & Attribution Rule

Differential testing gives **strong empirical evidence over deterministic boundary and PRNG inputs, not a formal proof**. We report exact execution counts and verdicts (`Equivalent`, `Diverged`, `CLatentBug`), mark unmeasured metrics (`coverage`, `miri_ok`) as `N/A` / `null`, and do not oversell offline replay fixtures as LLM accuracy.

## Ferrite-Bench Lite Results (Replay Mode — Human-Written References)

Running `cargo run -- bench --manifest bench/manifest.toml --provider replay` executes the verification engine across all **34 benchmark functions** (up to 10,012 deterministic executions per clean function; planted-bug functions stop at the iteration where the C defect triggers):

| Suite / Library | Tier | Functions | Compile Rate (`L0`) | Verified (`L2`) | `CLatentBug` Surfaced | Expected Verdict Match |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| `tier1_scalars` (`clamp_i32`, `gcd_u32`, `popcount_u32`, ...) | Tier 1 | 9 | 9 / 9 (100%) | 9 (`L2`) | 0 | 9 / 9 |
| `tier1_strings` (`cstr_len_bounded`, `count_char_ascii`, ...) | Tier 1 | 3 | 3 / 3 (100%) | 3 (`L2`) | 0 | 3 / 3 |
| `tier2_buffers` (`sum_bytes`, `fnv1a_hash32`, `reverse_bytes_in_place`, ...) | Tier 2 | 7 | 7 / 7 (100%) | 7 (`L2`) | 0 | 7 / 7 |
| `tier2_parsers` (`parse_u16_dec`, `hex_nibble`, `count_kv_lines`) | Tier 2 | 3 | 3 / 3 (100%) | 3 (`L2`) | 0 | 3 / 3 |
| `tier3_stateful` (`ringbuf_next_idx`, `ringbuf_used`, `token_bucket_step`, ...) | Tier 3 | 5 | 5 / 5 (100%) | 5 (`L2`) | 0 | 5 / 5 |
| `planted_bugs` (`bug_off_by_one_read`, `bug_signed_overflow_abs`, `bug_oob_write_reset`, `bug_empty_slice_head`) | Tier 1–2 | 4 | 4 / 4 (100%) | 4 (`L2` triaged) | **4** | 4 / 4 |
| `lib_checksum` (`adler32_step`, `crc32_byte`, `crc32_buf`) | Tier 1–2 | 3 | 3 / 3 (100%) | 3 (`L2` in bench; `L4` via `integrate`) | 0 | 3 / 3 |
| **Total (Replay Mode)** | **T1–T3** | **34** | **34 / 34 (100%)** | **34 / 34 (100%)** | **4** | **34 / 34 (100%)** |

Separately proven via CLI and automated tests:
- **L3 Stateful Ring-Buffer Demo**: `cargo test --test stateful_test` exercises `StatefulVerifier::verify_ringbuffer_l3` across 2,000 push/pop/len/is_empty/clear operations on an opaque `CRingBuf` handle vs `RustRingBuf`, plus fault-injection divergence detection.
- **L4 Hybrid C+Rust Integration**: `cargo run -- integrate --lib-dir bench/lib_checksum --provider replay` (and `tests/lib_checksum_test.rs`) generates `ferrite_<name>` C delegation shims + `extern "C"` Rust wrappers and passes `bench/lib_checksum/test_checksum.c` against the hybrid build.

## Replay Mode vs. Live Model Mode

Ferrite's `LlmProvider` trait (`src/provider.rs`) decouples translation synthesis from the deterministic verification engine:

1. **Replay Mode (`--provider replay`, default)**:
   - Loads `fixtures/replay/<fn_name>.rs.md` (with multi-attempt repair support via `<fn_name>.attempt1.rs.md`).
   - Zero network calls, zero API cost, 100% deterministic CI & Docker execution (`--network none`).
2. **Mock Mode (`--provider mock`)**:
   - In-memory canned responses for fast unit tests.
3. **OpenAI-Compatible HTTP Mode (`--provider openai`)**:
   - Sends `POST {FERRITE_API_BASE}/chat/completions` over plain HTTP (`http://`) with retries, wall-clock timeout, and USD budget cap (verified in tests against a local mock HTTP server; HTTPS endpoints require a local TLS proxy).
   - Activated via CLI or environment variables (`.env.example`):
     ```bash
     export FERRITE_PROVIDER=openai
     export FERRITE_API_BASE=http://127.0.0.1:8000/v1
     export FERRITE_API_KEY=your-api-key
     export FERRITE_MODEL=nvidia/Llama-3.3-Nemotron-Super-49B-v1
     cargo run -- --source-dir fixtures/clamp --provider openai
     ```

## Pipeline Architecture & Documentation

Comprehensive technical documentation is maintained in [`docs/`](docs/README.md):
- [System Architecture](docs/ARCHITECTURE.md) — 7-stage pipeline, component breakdown, and implemented vs. planned scope.
- [Verification Engine](docs/VERIFICATION_ENGINE.md) — Tri-binary triage, deterministic differential harness, guard pages, and latent bug detection.
- [Specification Guide](docs/SPECIFICATION.md) — `ferrite.toml` manifest schema, CLI reference, and Phase 1 signature scopes.
- [Evaluation Report](docs/EVALUATION_REPORT.md) — Replay Mode benchmark results, before/after examples, and current limitations.
- [Demo & Walkthrough Script](docs/DEMO.md) — Step-by-step commands for reproducing L2, repair, CLatentBug, L3, and L4 runs.
- [Architecture Decision Records (ADRs)](docs/ADR_SUMMARY.md) — Index of ADRs 0001 through 0011 (including [ADR 0011: Replay Provider and Offline-First Architecture](docs/adr/0011-replay-provider-and-offline-first.md)).

Implemented 7-stage pipeline:

1. **Analyze** (`src/analyze.rs`) — Invokes `clang -Xclang -ast-dump=json` when `clang` is available (with lexical C parser fallback), extracts functions, call-site callees, and feature vectors (ADR 0002, ADR 0007).
2. **Plan** (`src/plan.rs`) — Bottom-up topological sort over extracted call-graph dependencies.
3. **Translate** (`src/translate.rs`, `src/provider.rs`) — Safe Rust generation, `syn` AST contract & zero-`unsafe` validation, `rustc` compile gate, and counterexample-driven repair loop (ADR 0004, ADR 0008, ADR 0010, ADR 0011).
4. **Seed & Harness** (`src/verify/harness/gen.rs`) — Boundary seed corpus generation plus deterministic C shim (with OS guard-page slice protection), unified differential runner, and standalone C-only / Rust-only binaries.
5. **Verify** (`src/verify.rs`, `src/verify/stateful.rs`) — Differential execution and tri-binary triage (`Equivalent`, `Diverged`, `CLatentBug`) using ASan/UBSan or `-ftrapv` + OS guard pages, plus L3 stateful ring-buffer verification (ADR 0003).
6. **Integrate** (`src/integrate.rs`) — Source-level C delegation shims (`ferrite_<name>`), `extern "C"` Rust exports, and L4 original C test suite execution via `ferrite integrate` (ADR 0005, ADR 0009).
7. **Report** (`src/dashboard.rs`, `src/bench.rs`) — Terminal overview, `bench-results.json`, and standalone HTML dashboard (`dashboard.html`).

## Quick Start

```powershell
# 1. Run the single-function vertical slice (Replay Mode)
cargo run -- --source-dir fixtures/clamp --provider replay

# 2. Run the full 34-function Ferrite-Bench Lite suite (Replay Mode)
cargo run -- bench --manifest bench/manifest.toml --provider replay

# 3. Run L4 hybrid C+Rust integration on lib_checksum (Replay Mode)
cargo run -- integrate --lib-dir bench/lib_checksum --provider replay

# 4. Run the entire automated test suite
cargo test

# 5. Run inside isolated Linux Docker container (--network none)
./scripts/ferrite-docker.ps1 -Mode all
```

## License

Apache 2.0. See [LICENSE](LICENSE).
