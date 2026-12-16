# Ferrite Documentation Portal

Welcome to the technical documentation for **Ferrite**.

Ferrite translates C functions into safe Rust (validated via `syn` AST checks and `rustc`), executes the original C and candidate Rust side-by-side in a differential runner, and classifies outcomes via tri-binary triage (`Equivalent`, `Diverged`, or `CLatentBug`). By default (`--provider replay`), Ferrite runs offline using human-written reference Rust fixtures (`fixtures/replay/*.rs.md`).

---

## Documentation Roadmap

```mermaid
flowchart TD
    PORTAL["Ferrite Documentation Portal"]
    
    PORTAL --> ARCH["System Architecture<br/>(docs/ARCHITECTURE.md)"]
    PORTAL --> VERIF["Verification Engine &amp; Triage<br/>(docs/VERIFICATION_ENGINE.md)"]
    PORTAL --> SPEC["Manifest &amp; CLI Specification<br/>(docs/SPECIFICATION.md)"]
    PORTAL --> EVAL["Evaluation &amp; Compliance Report<br/>(docs/EVALUATION_REPORT.md)"]
    PORTAL --> ADR["Architecture Decision Records<br/>(docs/ADR_SUMMARY.md)"]
    PORTAL --> DEMO["Demo Walkthrough Script<br/>(docs/DEMO.md)"]
```

---

## Core Documents

### 1. [Technical Evaluation & Compliance Report](EVALUATION_REPORT.md)
Audit of Ferrite's offline Replay Mode evaluation and test suite:
- **30 Clean Reference Conversions + 4 Planted C Bugs** verified deterministically via `ferrite bench --provider replay`.
- **Unsafe Behavior Detection**: 4 planted C defects surfaced via tri-binary triage (ASan/UBSan on Linux, OS guard pages + `-ftrapv` on Windows), plus `syn` AST rejection of `unsafe` blocks and signature mismatches.
- **L3 & L4 Checks**: Standalone L3 ring-buffer sequence test (`tests/stateful_test.rs`) and L4 hybrid C+Rust integration (`ferrite integrate` / `tests/lib_checksum_test.rs`).
- **Documented Limitations**: Transparent disclosure of Replay Mode (no live LLM benchmark run yet), Phase 1 signature boundaries, and unimplemented roadmap items.

### 2. [System Architecture](ARCHITECTURE.md)
Walkthrough of the implemented 7-stage migration pipeline:
- **Analyze**: `clang -Xclang -ast-dump=json` (when `clang` is available) with lexical fallback, call-site callee extraction, and feature vectors.
- **Plan**: Bottom-up topological ordering over extracted callees.
- **Translate**: Safe Rust extraction, `syn` AST contract & zero-`unsafe` validation, `rustc` compile gate, and counterexample-driven repair retries (`ReplayProvider`, `MockProvider`, plain-HTTP `OpenAiCompatProvider`).
- **Seed & Harness**: Boundary seed synthesis and deterministic C shim (with OS guard pages), unified differential runner, and standalone C/Rust triage binaries.
- **Verify**: Differential fuzz execution, tri-binary triage (`CLatentBug` vs `Diverged`), and standalone L3 stateful ring-buffer demo (`StatefulVerifier`).
- **Integrate**: Source shim delegation (`ferrite_<name>`), `extern "C"` Rust wrappers, and L4 original C test suite execution (`Integrator`).
- **Report**: Terminal summary, `bench-results.json`, and standalone HTML dashboard.

### 3. [Verification Engine Deep Dive](VERIFICATION_ENGINE.md)
- Implemented vs. planned **Assurance Ladder** (`L0`, `L2`, `L3`, `L4` implemented; `L1`, `L5` planned).
- **Tri-Binary Differential Triage**: Unified, standalone C-only (under ASan/UBSan or `-ftrapv` + guard pages), and standalone Rust-only binaries.
- **Repair Loop**: Retry loop with compiler/counterexample feedback and `ReplayProvider` multi-attempt fixtures.
- **Latent C Bug Detection**: Real execution-based triage on the 4 planted defects without source-comment heuristics.

### 4. [Configuration & Specification Guide](SPECIFICATION.md)
- **`ferrite.toml` & `manifest.toml` Schemas**
- **CLI Reference** (`ferrite`, `ferrite bench`, `ferrite integrate`)
- **Environment Variables** and **Phase 1 Signature Scope**

### 5. [Architecture Decision Records (ADR) Summary](ADR_SUMMARY.md)
Summary and current implementation status of ADRs 0001 through 0011.

### 6. [Demo & Walkthrough Script](DEMO.md)
Reproducible commands for clean L2 migrations, L4 hybrid builds, divergence/repair, planted C bug triage, and L3 stateful ring-buffer fuzzing.

---

## Assurance Ladder (Implemented vs. Planned)

```
[L0] Compiles (rustc) & 0 unsafe AST policy    [Implemented]
  └── [L1] Synthesized Unit Tests              [Planned / Not Implemented]
        └── [L2] Differential Harness (10,012 deterministic runs)  [Implemented]
              └── [L3] Stateful Ring-Buffer Demo (2,000 ops)       [Implemented in StatefulVerifier]
                    └── [L4] Hybrid C+Rust Original Test Suite     [Implemented via `ferrite integrate`]
                          └── [L5] Formally Bounded (Kani / KLEE)  [Planned / Not Implemented]
```
