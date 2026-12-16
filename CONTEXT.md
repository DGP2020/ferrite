# Ferrite Domain Context

Ferrite is an automated C-to-Rust migration and verification tool that tests translations via differential execution and tri-binary triage.

## Language

**MigrationUnit**:
The atomic unit of planning, translation, and verification, containing a C function, its signature, Rust contract, callees, and feature vector.

**Dual-Layer Translation**:
The architecture where the translation provider produces an idiomatic, safe Rust function (`0 unsafe`), accompanied by a deterministically generated `extern "C"` FFI wrapper (`ferrite_<name>`) that bridges C callers to Rust.

**Signature Contract**:
The exact Rust function signature derived deterministically by `src/analyze.rs` and validated against candidate output using `syn` (`validate_rust_contract`) prior to compilation.

**Differential Harness**:
A unified in-process test binary linking both C (with OS guard-page slice protection) and Rust implementations, fed identical deterministic boundary and PRNG inputs.

**Tri-Binary Triage**:
The execution strategy compiling three distinct binaries (Unified Differential, standalone C-only under ASan/UBSan or `-ftrapv` + guard pages, and standalone Rust-only) to isolate whether a failure is a translation divergence or a latent bug in the original C codebase.

**C Latent Bug**:
A memory-safety or undefined-behavior defect present in the original C implementation that causes the C binary to fault/trap during triage while the safe Rust implementation succeeds cleanly.

**Source Shim**:
A generated C function body (`src/integrate.rs`) that delegates execution to the exported Rust companion symbol (`ferrite_<name>`), enabling hybrid C+Rust test suite verification.

**Clang AST Dump**:
The JSON representation of the Clang AST extracted via `clang -Xclang -ast-dump=json -fsyntax-only` when `clang` is available, with a lexical C extractor fallback.

**Assurance Level**:
The verification tier reached by a MigrationUnit (`L0`: compiles with 0 unsafe, `L2`: differential execution clean, `L3`: standalone stateful ring-buffer demo, `L4`: original C test suite passes against hybrid build; `L1` and `L5` planned).
