# Ferrite Configuration & Technical Specification

This document details the configuration formats, CLI interfaces, signature scopes, and runtime environments implemented in Ferrite.

---

## 1. Project Manifest Schema (`ferrite.toml`)

Ferrite reads per-library configuration from a manifest file named `ferrite.toml` (ADR 0009).

### Example `ferrite.toml`

```toml
version = 1

[library]
name = "lib_checksum"
include_dirs = ["."]
source_files = ["checksum.c"]
build_cmd = "cc -O2 -c checksum.c"
test_cmd = "cc -O2 test_checksum.c checksum.c -o test_checksum && ./test_checksum"
```

### Schema Definition

| Field | Type | Required | Implementation Status | Description |
| :--- | :--- | :---: | :---: | :--- |
| `version` | Integer | Yes | Used | Manifest version (`1`). |
| `library.name` | String | Yes | Used | Name of the target C library or component. |
| `library.compile_commands` | String | No | Parsed only | Reserved for `compile_commands.json` path (not yet parsed by `Analyzer`). |
| `library.include_dirs` | Array of Strings | No | Parsed only | Reserved for extra include search directories (`clang` uses source file parent dir automatically). |
| `library.source_files` | Array of Strings | No | Used | List of C source files analyzed by `Integrator`. |
| `library.build_cmd` | String | No | Parsed only | Reserved for custom library build steps. |
| `library.test_cmd` | String | No | Used (C file lookup) | `Integrator` resolves the `test_*.c` file referenced here (or falls back to `test_*.c` in `lib_dir`). |
| `defines` | Array of Strings | No | Parsed only | Reserved for custom `-D<macro>` flags. |
| `skip` | Array of Strings | No | Parsed only | Reserved for skipping functions. |
| `clusters` | Map of String $\rightarrow$ Array | No | Parsed only | Reserved for Phase 2 multi-function clustering. |

---

## 1.5. Benchmark Manifest Schema (`bench/manifest.toml`)

For offline evaluation and multi-tier benchmarking, Ferrite defines `bench/manifest.toml` (ADR 0011):

```toml
version = 1

[[entries]]
name = "clamp_i32"
library = "tier1_scalars"
source = "bench/tier1/scalars.c"
tier = 1
expected_verdict = "Equivalent"
```

| Field | Type | Description |
| :--- | :--- | :--- |
| `version` | Integer | Schema version (`1`). |
| `entries[].name` | String | Target C function identifier. |
| `entries[].library` | String | Logical component, library, or difficulty grouping. |
| `entries[].source` | String | Relative file path containing the C function definition. |
| `entries[].tier` | Integer | Difficulty tier (`1` = scalars/strings, `2` = buffers/parsers, `3` = stateful math helpers). |
| `entries[].expected_verdict` | String | Expected outcome (`Equivalent`, `CLatentBug`, or `Diverged`). |

---

## 2. Command Line Interface (CLI)

```bash
ferrite [OPTIONS] [COMMAND]
```

### Default Run Options

| Flag | Default | Description |
| :--- | :--- | :--- |
| `--source-dir <PATH>` | `fixtures/clamp` | Path to the directory or individual C source file to analyze and migrate. |
| `--config <PATH>` | `None` | Path to a custom `ferrite.toml` configuration manifest. |
| `--work-dir <PATH>` | `ferrite-out` | Output workspace for generated harnesses, seed corpora, and dashboards. |
| `--policy <POLICY>` | `static` | Model routing policy (`static` or `cascade`). |
| `--provider <PROVIDER>` | `replay` | Translation provider (`replay`, `mock`, or `openai`). |
| `--help` / `-h` | | Print help and argument information. |
| `--version` / `-V` | | Print Ferrite version. |

### Subcommands

#### `ferrite bench`
Runs Ferrite-Bench Lite against a manifest, writes `bench-results.json`, and prints an ANSI leaderboard table.

| Flag | Default | Description |
| :--- | :--- | :--- |
| `--manifest <PATH>` | `bench/manifest.toml` | Path to the benchmark manifest TOML. |
| `--work-dir <PATH>` | `ferrite-out` | Output workspace for results and harnesses. |
| `--provider <PROVIDER>` | `replay` | Translation provider (`replay`, `mock`, or `openai`). |

#### `ferrite integrate`
Migrates all functions listed in `<lib_dir>/ferrite.toml`, L2-verifies each, emits `ferrite_<name>` C delegation shims and `extern "C"` Rust wrappers, links the hybrid C+Rust binary against the library's C test file, and verifies L4 test passage.

| Flag | Default | Description |
| :--- | :--- | :--- |
| `--lib-dir <PATH>` | `bench/lib_checksum` | Path to the C library directory containing `ferrite.toml`. |
| `--work-dir <PATH>` | `ferrite-out` | Output workspace for hybrid shims and runners. |
| `--provider <PROVIDER>` | `replay` | Translation provider (`replay`, `mock`, or `openai`). |

### Environment Variables

| Variable | Default | Description |
| :--- | :--- | :--- |
| `FERRITE_PROVIDER` | `replay` | Provider selection override (`replay`, `mock`, or `openai`). |
| `FERRITE_REPLAY_DIR` | `fixtures/replay` | Path to the directory containing `.rs.md` replay translation fixtures. |
| `FERRITE_API_BASE` | `http://127.0.0.1:8000/v1` | Base URL for a plain-HTTP (`http://`) OpenAI-compatible server (HTTPS requires a local TLS proxy). |
| `FERRITE_API_KEY` | *(empty)* | Authorization Bearer token for HTTP model completions. |
| `FERRITE_MODEL` | `nvidia/Llama-3.3-Nemotron-Super-49B-v1` | Target model identifier passed in completion payloads. |

### Quick Start Commands

```bash
# Run migration on default fixtures using offline replay mode
cargo run -- --source-dir fixtures/clamp --provider replay

# Run the 34-function benchmark suite offline
cargo run -- bench --manifest bench/manifest.toml --provider replay

# Run L4 hybrid C+Rust integration on lib_checksum offline
cargo run -- integrate --lib-dir bench/lib_checksum --provider replay
```

---

## 3. Signature & Type Scope

### Phase 1 Implemented Scope (`src/analyze.rs`, `src/verify/harness/gen.rs`)

| C Construct | Rust Idiomatic Contract | Deterministic FFI / Harness Mapping |
| :--- | :--- | :--- |
| **Scalar Primitives** (`int`, `uint32_t`, `int64_t`, `uint64_t`, `size_t`, `uint8_t`, `int8_t`, `uint16_t`, `int16_t`, `float`, `double`, `bool`) | Native types (`i32`, `u32`, `i64`, `u64`, `usize`, `u8`, `i8`, `u16`, `i16`, `f32`, `f64`, `bool`) | Pass-by-value |
| **Bounded Input Buffer** (`const uint8_t *buf, size_t len`) | Immutable slice `&[u8]` | Guard-paged pointer + length reconstruction |
| **Bounded Output Buffer** (`uint8_t *buf, size_t len`) | Mutable slice `&mut [u8]` | Guard-paged pointer + length reconstruction + writeback |
| **NUL-Terminated Strings** (`const char *str`) | String slice `&str` | `CStr::to_str` conversion |

### Deferred to Phase 2 (Not Implemented in `parse_c_signature`)
- Scalar out-pointers (`int *out` — `parse_c_signature` currently returns `None` for non-`uint8_t`/`char` pointers so unsupported signatures are skipped rather than mis-typed).
- Raw pointer return types.
- Structs, unions, bitfields, function pointers, and varargs (`va_list`, `...`).

---

## 4. Contract Specification: Fenced Code & AST Enforcement

### Fenced Markdown Code Contract (ADR 0010)
1. `extract_rust_code` extracts the ````rust```` fenced block (or raw `pub fn`/`fn`).
2. `validate_rust_contract` parses the output with `syn::parse_file` and checks:
   - `pub` visibility and exact function name matching `unit.rust_contract_sig`.
   - Exact parameter count, parameter types, and return type.
   - **Zero `unsafe` items or `unsafe` blocks** (`unsafe_count == 0`).
3. `check_rust_compiles` verifies compilation with `rustc --crate-type lib --emit=metadata`.

---

## 5. Execution Environment & Timeouts

- **Linux / Docker (`docker/Dockerfile`)**: Supports full `clang`, `gcc`, `AddressSanitizer`, and `UndefinedBehaviorSanitizer` (`-fsanitize=address,undefined`).
- **Windows (`gcc` / MinGW)**: Supports `ferrite` differential execution with OS guard pages (`VirtualAlloc`/`VirtualProtect`) and `-ftrapv` signed overflow trapping when `libasan`/`libubsan` are absent.
- **Process Timeout**: Differential runner execution is bounded by a 10-second wall-clock timeout in `src/verify.rs`.
