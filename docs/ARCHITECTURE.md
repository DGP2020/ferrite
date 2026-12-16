# Ferrite System Architecture

Ferrite is an execution-verified C-to-Rust migration agent that operates under a strict principle: **The provider proposes; a deterministic verification engine disposes.**

Every claim of equivalence or latent defect exposure comes from compiling and executing C and Rust code—never from model self-evaluation.

---

## 1. High-Level Architecture

Ferrite processes C codebases function-by-function along a **7-stage implemented pipeline**:

```mermaid
flowchart TD
    C_SRC["C Source Files + ferrite.toml"] --> S1["1. ANALYZE<br/>(Clang JSON AST / Lexical Fallback &amp; Callees)"]
    S1 --> S2["2. PLAN<br/>(Bottom-Up Topological Sort)"]
    S2 --> S3["3. TRANSLATE<br/>(Provider + syn Contract &amp; Unsafe Audit + rustc Gate)"]
    S3 --> S4["4. SEED &amp; HARNESS<br/>(Boundary Seeds + Guard-Paged C Shim + Tri-Binary Sources)"]
    S4 --> S5{"5. VERIFY<br/>(Differential Runner + Tri-Binary Triage)"}

    S5 -- "Mismatch (C Clean)" --> REP["Repair Retry Loop<br/>(Counterexample Feedback)"]
    REP --> S3

    S5 -- "C Crashes / Sanitizer / Trap" --> BUG["CLatentBug Verdict<br/>(Safe Rust vs Faulting C)"]
    S5 -- "Equivalent (L2)" --> S6["6. INTEGRATE<br/>(ferrite_&lt;name&gt; C Shims &amp; L4 Test Suite)"]
    S6 --> S7["7. REPORT<br/>(Terminal, bench-results.json &amp; HTML Dashboard)"]

    subgraph Routing ["Model Policy &amp; Provider Layer"]
        MP["ModelPolicy<br/>(StaticPolicy / CascadePolicy)"]
        PL["LlmProvider<br/>(ReplayProvider / MockProvider / OpenAiCompatProvider)"]
    end

    PL --> MP
    MP --> S3
    MP --> REP
```

---

## 2. The 7 Implemented Pipeline Stages

### Stage 1: Analyze (`src/analyze.rs`)
- **Inputs**: C source files or directories (`--source-dir` or `ferrite.toml` `source_files`).
- **Mechanism (ADR 0002)**: Invokes `clang -Xclang -ast-dump=json -fsyntax-only` when `clang` is available on `PATH`, filtering AST declarations to the target file and counting AST nodes/callees (`CallExpr` -> `DeclRefExpr`). When `clang` is absent, falls back to the built-in lexical C extractor with call-site callee detection.
- **Feature Extraction**: Populates `FeatureVector` (`pointer_op_count`, `buffer_length_pairs`, `ast_node_count`, `line_count`, `has_loops`, `has_pointers`, `has_strings`, `has_out_params`, `harnessable`, `callee_count`).
- **Output**: `MigrationUnit` values with declared C signatures and deterministic Rust signature contracts (ADR 0007).

### Stage 2: Plan (`src/plan.rs`)
- **Topological Ordering**: `Planner::order` performs a depth-first bottom-up topological sort using extracted `callees`, scheduling callees before callers.
- **Note on Clustering**: `ferrite.toml` parses optional `[clusters]` configuration, while Phase 1 migration operates per-function `MigrationUnit`.

### Stage 3: Translate (`src/translate.rs`, `src/provider.rs`, `src/policy.rs`)
- **Provider Abstraction (ADR 0001, ADR 0011)**:
  - **`ReplayProvider` (Default / Offline)**: Loads human-written reference Rust translations from `fixtures/replay/<fn_name>.rs.md`, with multi-attempt repair fixtures (`<fn_name>.attempt1.rs.md`).
  - **`MockProvider`**: In-memory canned responses for deterministic unit tests.
  - **`OpenAiCompatProvider`**: Plain-HTTP (`http://`) client (`POST {base}/chat/completions`) with retries, timeout, token/latency parsing, and USD budget cap. (HTTPS requires a local TLS proxy; Anthropic/Google native adapters are not implemented.)
- **AST Contract & Safety Enforcement (ADR 0010)**:
  - Extracts a fenced ````rust```` code block (`extract_rust_code`).
  - Parses with `syn` (`validate_rust_contract`) to verify `pub` visibility, matching function name, parameter types, return type, and **0 `unsafe` items/blocks** before running `rustc --crate-type lib --emit=metadata`.
- **Policy & Repair Loop (ADR 0008)**:
  - `StaticPolicy` and `CascadePolicy` (`Nano` -> `Super` -> `Ultra`) select tiers across initial translation and repair retries (`Translator::translate_and_verify`).
  - *Planned / Not Implemented*: `PredictivePolicy`, `Idiom Memory`, and a separate `Lift` stage are future work.

### Stage 4: Seed & Harness (`src/verify/harness/gen.rs`)
- **Seed Corpus**: Writes boundary seed artifacts under `<work_dir>/harnesses/<fn_name>/corpus/`.
- **Deterministic Harness Generation (ADR 0004, ADR 0007)**:
  - Emits `<fn_name>_shim.c` wrapping slice buffers with OS guard pages (`VirtualAlloc`/`VirtualProtect` on Windows, `mmap`/`mprotect` on POSIX) so out-of-bounds reads/writes immediately trigger a hardware fault.
  - Emits three executable sources for Tri-Binary Triage:
    1. `<fn_name>_fuzz.rs`: Unified differential runner executing 10,012 deterministic boundary + PRNG inputs against both Rust and C.
    2. `<fn_name>_c_only.c`: Standalone C driver using the identical input sequence.
    3. `<fn_name>_rust_only.rs`: Standalone Rust driver using the identical input sequence.

### Stage 5: Verify (`src/verify.rs`, `src/verify/stateful.rs`)
- **Gate 1**: `rustc --crate-type lib --emit=metadata` compile gate (`L0`). (Repository-wide `cargo clippy --all-targets -- -D warnings` runs in CI.)
- **Gate 2**: Unified differential runner execution with a 10-second wall-clock timeout.
- **Gate 3**: **Tri-Binary Triage (ADR 0003)** on any mismatch or crash:
  - Compiles and runs the standalone Rust-only binary with debug assertions.
  - Compiles and runs the standalone C-only binary with `-fsanitize=address,undefined -fno-omit-frame-pointer -g` when supported by the C compiler (e.g. Linux CI / Docker), falling back to `-ftrapv` plus OS guard pages when sanitizer runtimes are absent (e.g. Windows MinGW).
  - If standalone C faults/aborts while standalone Rust succeeds, the verdict is `VerdictKind::CLatentBug`; if both execute cleanly with different outputs (or Rust panics), the verdict is `VerdictKind::Diverged`.
- **Stateful L3 Demo (`src/verify/stateful.rs`)**: `StatefulVerifier::verify_ringbuffer_l3` exercises a standalone opaque C `CRingBuf` handle vs `RustRingBuf` across 2,000 randomized `Push`/`Pop`/`Len`/`IsEmpty`/`Clear` operations (`tests/stateful_test.rs`).

### Stage 6: Integrate (`src/integrate.rs`, ADR 0005, ADR 0009)
- **Source-Level Delegation Shims & FFI Exports**:
  - `Integrator::migrate_and_verify_l4` translates and L2-verifies every function in `ferrite.toml`, generates `ferrite_<name>` C delegation shims and `#[no_mangle] pub extern "C" fn ferrite_<name>` Rust wrappers, compiles and links them against the library's C test file (discovered from `test_cmd` or `test_*.c`), and promotes units to **`AssuranceLevel::L4`** when the C test suite passes (`ferrite integrate`).

### Stage 7: Report (`src/dashboard.rs`, `src/bench.rs`)
- **Terminal Dashboard**: ANSI summary showing assurance breakdown (`L4`, `L3`, `L2`, `CLatentBug`, `L0`, `Failed`), execution counts, and unsafe line counts.
- **HTML Dashboard (`dashboard.html`)**: Standalone dark-mode HTML report with HTML-escaped unit cards (unmeasured `coverage` and `miri_ok` display as `N/A`).
- **Benchmark Output (`bench-results.json`)**: Structured JSON results and ASCII leaderboard table from `ferrite bench`.

---

## 3. Subsystem Components

| Module | Primary Responsibility | Associated ADRs |
| :--- | :--- | :--- |
| [`src/models.rs`](../src/models.rs) | Domain entities (`MigrationUnit`, `Verdict`, `AssuranceLevel`, `LibraryConfig`) | ADR 0007, ADR 0009 |
| [`src/analyze.rs`](../src/analyze.rs) | Clang JSON AST (`clang -Xclang -ast-dump=json`) + lexical fallback, callees, features | ADR 0002, ADR 0007 |
| [`src/plan.rs`](../src/plan.rs) | Bottom-up topological scheduling over `callees` | ADR 0007 |
| [`src/translate.rs`](../src/translate.rs) | Prompt/repair loop, `syn` contract + zero-`unsafe` validation, `rustc` gate | ADR 0004, ADR 0008, ADR 0010 |
| [`src/provider.rs`](../src/provider.rs) | `ReplayProvider`, `MockProvider`, and plain-HTTP `OpenAiCompatProvider` | ADR 0001, ADR 0011 |
| [`src/verify.rs`](../src/verify.rs) | Differential campaign and Tri-Binary Triage (`runner`, `c_only`, `rust_only`) | ADR 0003, ADR 0006 |
| [`src/verify/harness/gen.rs`](../src/verify/harness/gen.rs) | Guard-paged C shims and unified/standalone harness generation | ADR 0004, ADR 0007 |
| [`src/verify/stateful.rs`](../src/verify/stateful.rs) | Standalone L3 stateful ring-buffer sequence verifier (`StatefulVerifier`) | ADR 0003 |
| [`src/integrate.rs`](../src/integrate.rs) | Hybrid C+Rust `ferrite_<name>` shims and L4 test suite execution (`Integrator`) | ADR 0005, ADR 0009 |
| [`src/bench.rs`](../src/bench.rs) | Ferrite-Bench Lite runner, expectation matching, and leaderboard | ADR 0011 |
| [`src/policy.rs`](../src/policy.rs) | `StaticPolicy` and `CascadePolicy` tier routing | ADR 0001 |
| [`src/dashboard.rs`](../src/dashboard.rs) | Terminal rendering and standalone HTML report generation | ADR 0001 |

---

## 4. Architectural Invariants

1. **Deterministic Authority**: Equivalence is decided strictly by compilation and execution, never by LLM self-grading.
2. **Safe by Construction**: Candidate Rust translations containing `unsafe` items/blocks are rejected by `syn` AST inspection before compilation; FFI pointer marshaling lives solely in deterministically generated wrappers (`src/integrate.rs`).
3. **Honest Telemetry**: Unmeasured metrics (`coverage_c_percent`, `coverage_rust_percent`, `miri_ok`) are stored as `None` (`null` in JSON) and displayed as `N/A`, never fabricated.
4. **Isolated Workspaces**: Generated shims, harnesses, and reports are written under `work_dir` (default `ferrite-out/`) with a 10-second execution timeout per differential run.
