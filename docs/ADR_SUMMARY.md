# Architecture Decision Records (ADR) Summary

This document indexes the 11 Architecture Decision Records (ADRs) in `docs/adr/` and notes the exact implementation status of each decision in the current codebase.

---

## ADR Index

| ADR ID | Title | Status | Implementation Status in v0.1 | Decision Summary |
| :---: | :--- | :---: | :---: | :--- |
| [0001](adr/0001-pure-rust-orchestrator-with-offline-python.md) | Pure Rust Core Orchestrator with Offline Python Analysis | Accepted | **Implemented (Rust core)** | Core CLI, provider client, analyzer, scheduler, harness runner, and dashboard are pure Rust. (Offline Python router training is deferred.) |
| [0002](adr/0002-clang-ast-dump-json-for-analysis.md) | Clang JSON AST Dump for C Semantic Analysis | Accepted | **Implemented (`ast-dump=json` + lexical fallback)** | Invokes `clang -Xclang -ast-dump=json -fsyntax-only` when `clang` is present, with lexical fallback; `clang -E -dM` macro table is not yet implemented. |
| [0003](adr/0003-tri-binary-differential-triage.md) | Tri-Binary In-Process Differential Fuzzing in Linux Environment | Accepted | **Implemented (deterministic tri-binary)** | Runs Unified differential, standalone C-only (ASan/UBSan or `-ftrapv` + guard pages), and standalone Rust-only binaries. Uses deterministic boundary + LCG PRNG inputs rather than `cargo-fuzz`. |
| [0004](adr/0004-dual-layer-translation-with-template-ffi.md) | Dual-Layer Translation with Deterministic FFI Generation | Accepted | **Implemented** | Candidate translations are pure safe Rust; `extern "C"` FFI wrappers are deterministically generated in `src/integrate.rs`. |
| [0005](adr/0005-source-shim-injection-for-hybrid-builds.md) | Source-Level Shim Injection with Per-Library `ferrite.toml` Configuration | Accepted | **Implemented (`ferrite integrate`)** | Generates `ferrite_<name>` C delegation shims and links Rust FFI exports against the library's C test suite (`Integrator`). |
| [0006](adr/0006-wsl2-runtime-and-single-threaded-verification.md) | WSL2 Linux Runtime and Single-Threaded Verification Execution | Accepted | **Docker/CI Implemented** | `docker/Dockerfile`, `scripts/ferrite-docker.ps1`, and `.github/workflows/ci.yml` execute verification in Linux (`clang` + ASan/UBSan); verification runs single-threaded. |
| [0007](adr/0007-phase1-signature-scope.md) | Phase 1 Signature Scope: Primitives, Slices, Strings, and Out-Pointers | Accepted | **Partial (primitives, slices, strings)** | Primitive scalars, `&[u8]`/`&mut [u8]` buffer+len pairs, and `&str` are implemented; scalar out-pointers (`T *out`) and structs remain deferred. |
| [0008](adr/0008-reproduction-check-repair-loop.md) | Two-Phase Reproduction Check for Counterexample Repair | Accepted | **Implemented (counterexample-gated repair)** | `Translator::translate_and_verify` retries failed/diverging translations with counterexample feedback when counterexample evidence is recorded. |
| [0009](adr/0009-ferrite-toml-manifest-schema.md) | Project Manifest Schema (`ferrite.toml`) | Accepted | **Implemented (core fields)** | `LibraryConfig` parses `ferrite.toml`; `Integrator` consumes `source_files` and locates test files from `test_cmd`. |
| [0010](adr/0010-fenced-code-contract-syn-validation.md) | Fenced Markdown Code Block Contract with AST Signature Enforcement | Accepted | **Implemented** | Extracts fenced ````rust```` blocks and validates visibility, function name, parameter/return types, and `0 unsafe` usage via `syn`. |
| [0011](adr/0011-replay-provider-and-offline-first.md) | Replay Provider and Offline-First Verification Architecture | Accepted | **Implemented** | `ReplayProvider` (default), `MockProvider`, and plain-HTTP `OpenAiCompatProvider` behind `LlmProvider`, with strict Replay attribution. |
