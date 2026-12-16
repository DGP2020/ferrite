# Ferrite Verification Engine

The **Verification Engine** is the deterministic core of Ferrite. Equivalence between C and Rust is tested empirically through differential execution, compiler/OS fault isolation, and integration against original C test suites—never by LLM self-evaluation.

---

## 1. The Assurance Ladder

| Level | Name | Status in v0.1 | Verification Method |
| :---: | :--- | :---: | :--- |
| **L0** | **Syntactic & Contract** | **Implemented** | `syn` AST contract + zero-`unsafe` check and `rustc --crate-type lib --emit=metadata` (`cargo clippy` enforced in CI). |
| **L1** | **Unit Tested** | *Planned* | Not implemented as a separate gate in v0.1. |
| **L2** | **Differentially Tested** | **Implemented** | Unified C+Rust differential runner across 10,012 deterministic boundary + PRNG inputs (`Verifier::verify`). |
| **L3** | **Stateful API Tested** | **Demo Implemented** | `StatefulVerifier::verify_ringbuffer_l3` tests 2,000 randomized `Push`/`Pop`/`Len`/`IsEmpty`/`Clear` ops on `CRingBuf` vs `RustRingBuf` (`tests/stateful_test.rs`). |
| **L4** | **Hybrid Integrated** | **Implemented** | `Integrator::migrate_and_verify_l4` (`ferrite integrate`) links `ferrite_<name>` C delegation shims + Rust FFI exports and runs the library's C test suite. |
| **L5** | **Formally Bounded** | *Planned* | Not implemented in v0.1 (symbolic execution / Kani deferred). |

---

## 2. Tri-Binary Differential Triage (`src/verify.rs`)

When a discrepancy or crash occurs during differential execution, Ferrite compiles and executes three separate binaries to distinguish a Rust translation defect from a latent defect in the original C code:

```mermaid
flowchart TD
    INPUT["Deterministic Boundary + PRNG Inputs"] --> DIFF{"1. Unified Differential Binary<br/>(Guard-Paged C Shim + Safe Rust)"}

    DIFF -- "All 10,012 Executions Match" --> EQUIV["Verdict: Equivalent (L2)"]
    DIFF -- "Mismatch (Exit 42) or Crash" --> TRIAGE["Tri-Binary Triage"]

    TRIAGE --> R_BIN["2. Standalone Rust-Only Binary<br/>(rustc -C debug-assertions=on)"]
    TRIAGE --> C_BIN["3. Standalone C-Only Binary<br/>(ASan/UBSan or -ftrapv + Guard Pages)"]

    R_BIN -- "Rust Panics / Fails" --> DIVERGED["Verdict: Diverged (L0)<br/>(Rust defect -> Repair Loop)"]
    R_BIN -- "Rust Succeeds" --> C_CHECK{"Check C-Only Binary"}
    C_CHECK -- "C Faults / Sanitizer / Trap" --> LATENT["Verdict: CLatentBug (L2)<br/>(C defect exposed; Rust safe)"]
    C_CHECK -- "C Clean" --> DIVERGED
```

### Triage Matrix

| Differential Outcome | Rust-Only Binary | C-Only Binary (`ASan/UBSan` or `-ftrapv` + Guard Pages) | Verdict |
| :--- | :--- | :--- | :--- |
| Identical outputs for 10,012 runs | *(not needed)* | *(not needed)* | **`Equivalent` (`L2`)** |
| Output mismatch (`exit 42`) | Clean (`exit 0`) | Clean (`exit 0`) | **`Diverged` (`L0`)** |
| Output mismatch (`exit 42`) or crash | Clean (`exit 0`) | ASan/UBSan error, `-ftrapv` abort, or guard-page fault | **`CLatentBug` (`L2`)** |
| Rust runtime panic | Panics (`exit != 0`) | Clean (`exit 0`) | **`Diverged` (`L0`)** |
| Compile / link error | N/A | N/A | **`CompileFailed` / `HarnessFailed`** |

---

## 3. Deterministic Harness & OS Guard Pages (`src/verify/harness/gen.rs`)

For every `MigrationUnit` in Phase 1 scope, `HarnessGen::from_template` deterministically emits:
1. **`<fn_name>_shim.c`**:
   - Wraps slice inputs (`&[u8]` / `&mut [u8]`) in a two-page buffer where the second page is marked inaccessible (`VirtualAlloc` + `VirtualProtect(PAGE_NOACCESS)` on Windows; `mmap` + `mprotect(PROT_NONE)` on POSIX).
   - Places the `len` buffer bytes flush against the guard-page boundary (`page0 + page_size - len`), so any off-by-one read (`buf[len]`), off-by-one write (`buf[len] = 0`), or empty-slice dereference (`buf[0]` when `len == 0`) triggers an immediate hardware memory fault (`SIGSEGV` / `STATUS_ACCESS_VIOLATION`) even on platforms without AddressSanitizer.
2. **`<fn_name>_fuzz.rs`**, **`<fn_name>_c_only.c`**, and **`<fn_name>_rust_only.rs`**:
   - Share an identical deterministic input generator:
     - **Scalars**: `0`, `1`, `-1`, `10`, `100`, `-5`, `255`, `i32::MAX`, `i32::MIN`, followed by 64-bit LCG PRNG values up to 10,012 iterations.
     - **Slices (`&[u8]` / `&mut [u8]`)**: Lengths `0`, `1`, `4`, `16`, followed by PRNG lengths `< 64`.
     - **Strings (`&str`)**: Lengths `0`, `1`, `5`, `12`, followed by ASCII bytes (`32..126`) of length `< 32`.
   - Accept an optional target iteration index (`argv[1]`) so Tri-Binary Triage can re-execute the exact failing input in isolation.

> [!NOTE]
> Code coverage (`coverage_c_percent`, `coverage_rust_percent`) and Miri (`miri_ok`) are not currently executed by `Verifier`; those fields are recorded honestly as `None` (`null` in JSON) rather than hardcoded estimates.

---

## 4. Repair Loop (`src/translate.rs`)

`Translator::translate_and_verify` retries failed compilations and counterexample divergences up to `max_repairs` (default `2`):
1. Rejects any candidate containing `unsafe` items/blocks or failing `syn` signature contract matching before `rustc` is invoked.
2. On `VerdictKind::Diverged`, passes the failing Rust code and differential counterexample notes (`DIVERGED: iter=..., rust=..., c=...`) into `build_repair_prompt` and requests a repaired translation (supporting `ReplayProvider` multi-attempt fixtures `<fn_name>.attempt1.rs.md` $\rightarrow$ `<fn_name>.rs.md`, tested in `tests/provider_test.rs`).

---

## 5. Planted C Latent Bug Suite (`bench/planted_bugs/bugs.c`)

`Verifier` classifies defects strictly from execution signals (no source-comment scanning or keyword matching), verified in `tests/verify_test.rs::verifier_triages_c_latent_bugs_without_bug_comments`:

| Bug Identifier | C Defect | Observed Trigger in Triage | Safe Rust Handling |
| :--- | :--- | :--- | :--- |
| `bug_off_by_one_read` | Loops `i <= len`, reading `buf[len]` | Guard-page fault / ASan OOB read (manual CWE-125) | `buf.iter()` stays within bounds |
| `bug_signed_overflow_abs` | Negates `INT_MIN` via `-x` | UBSan `signed-integer-overflow` (Linux) or `-ftrapv` abort (Windows) (manual CWE-190) | `x.saturating_abs()` |
| `bug_oob_write_reset` | Loops `i <= len`, writing `buf[len] = 0` | Guard-page fault / ASan OOB write (manual CWE-787) | `buf.iter_mut()` stays within bounds |
| `bug_empty_slice_head` | Reads `buf[len]` when `len == 0` | Guard-page fault / ASan OOB read (manual CWE-125) | `buf.first().copied().unwrap_or(0)` |
