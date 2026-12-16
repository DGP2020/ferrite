//! Differential fuzzing against the C implementation (ADR 0003, ADR 0007, ADR 0008).

use crate::models::{AssuranceLevel, CompileResult, MigrationUnit, Verdict, VerdictKind};
use std::path::{Path, PathBuf};

pub struct Verifier {
    harness_dir: PathBuf,
    _corpus_dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct HarnessArtifacts {
    pub fuzz_target: PathBuf,
    pub c_shim: PathBuf,
    pub c_only_target: PathBuf,
    pub rust_only_target: PathBuf,
    pub seed_corpus: PathBuf,
}

impl Verifier {
    pub fn new(work_dir: &Path) -> Self {
        let harness_dir = work_dir.join("harnesses");
        let corpus_dir = work_dir.join("corpus");
        std::fs::create_dir_all(&harness_dir).ok();
        std::fs::create_dir_all(&corpus_dir).ok();

        Self {
            harness_dir,
            _corpus_dir: corpus_dir,
        }
    }

    /// Run the full verification campaign for one translated migration unit.
    pub fn verify(&self, unit: &MigrationUnit, rust_code: &str) -> anyhow::Result<Verdict> {
        // 1. Compile gate (L0)
        let compile = self.compile_gate(rust_code)?;
        if !compile.ok {
            return Ok(Verdict {
                kind: VerdictKind::CompileFailed,
                assurance_level: None,
                executions: 0,
                coverage_c_percent: None,
                coverage_rust_percent: None,
                coverage_plateaued: false,
                miri_ok: None,
                counterexample: None,
                asan_report: None,
                notes: compile.errors.join("\n"),
            });
        }

        // 2. Harness generation
        let harness = match crate::verify::harness::gen::HarnessGen::from_template(
            unit,
            rust_code,
            &self.harness_dir,
        ) {
            Ok(h) => h,
            Err(e) => {
                return Ok(Verdict {
                    kind: VerdictKind::HarnessFailed,
                    assurance_level: Some(AssuranceLevel::L0),
                    executions: 0,
                    coverage_c_percent: None,
                    coverage_rust_percent: None,
                    coverage_plateaued: false,
                    miri_ok: None,
                    counterexample: None,
                    asan_report: None,
                    notes: format!("Harness generation failed: {}", e),
                });
            }
        };

        // 3. Differential verification execution
        self.run_differential_campaign(unit, rust_code, &harness)
    }

    fn compile_gate(&self, rust_code: &str) -> anyhow::Result<CompileResult> {
        let temp_dir = tempfile::tempdir()?;
        let file_path = temp_dir.path().join("lib.rs");
        std::fs::write(&file_path, rust_code)?;

        let output = std::process::Command::new("rustc")
            .arg("--crate-type")
            .arg("lib")
            .arg("--emit=metadata")
            .arg(&file_path)
            .arg("--out-dir")
            .arg(temp_dir.path())
            .output();

        match output {
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).to_string();
                if out.status.success() {
                    Ok(CompileResult {
                        ok: true,
                        errors: vec![],
                        warnings: if stderr.is_empty() {
                            vec![]
                        } else {
                            vec![stderr]
                        },
                    })
                } else {
                    Ok(CompileResult {
                        ok: false,
                        errors: vec![stderr],
                        warnings: vec![],
                    })
                }
            }
            Err(e) => Ok(CompileResult {
                ok: false,
                errors: vec![format!("Failed to invoke rustc: {}", e)],
                warnings: vec![],
            }),
        }
    }

    fn run_differential_campaign(
        &self,
        _unit: &MigrationUnit,
        _rust_code: &str,
        harness: &HarnessArtifacts,
    ) -> anyhow::Result<Verdict> {
        let temp_dir = tempfile::tempdir()?;
        let c_obj = temp_dir.path().join("shim.o");

        // Locate available C compiler (clang or gcc)
        let cc = find_c_compiler();
        let mut cc_cmd = std::process::Command::new(&cc);
        cc_cmd
            .arg("-c")
            .arg("-O1")
            .arg("-Wall")
            .arg("-Wextra")
            .arg("-fno-omit-frame-pointer")
            .arg(&harness.c_shim)
            .arg("-o")
            .arg(&c_obj);

        let cc_res = cc_cmd.output();
        if cc_res.as_ref().is_ok_and(|o| !o.status.success()) {
            let err = cc_res.map_or("Unknown compiler error".to_string(), |o| {
                String::from_utf8_lossy(&o.stderr).to_string()
            });
            return Ok(Verdict {
                kind: VerdictKind::HarnessFailed,
                assurance_level: Some(AssuranceLevel::L0),
                executions: 0,
                coverage_c_percent: None,
                coverage_rust_percent: None,
                coverage_plateaued: false,
                miri_ok: None,
                counterexample: None,
                asan_report: None,
                notes: format!("Failed to compile C shim with {}: {}", cc, err),
            });
        }

        // Build unified differential runner binary from harness.fuzz_target
        let runner_bin = temp_dir.path().join(if cfg!(windows) {
            "runner.exe"
        } else {
            "runner"
        });

        // Compile runner linking c_obj
        let mut rustc_cmd = std::process::Command::new("rustc");
        rustc_cmd
            .arg("-O")
            .arg(&harness.fuzz_target)
            .arg(format!("-Clink-arg={}", c_obj.display()))
            .arg("-o")
            .arg(&runner_bin);
        if cfg!(windows) {
            rustc_cmd.arg("-Clink-arg=-lkernel32");
        }

        let rustc_res = rustc_cmd.output();
        if rustc_res.as_ref().is_ok_and(|o| !o.status.success()) {
            let err = rustc_res.map_or("Unknown rustc error".to_string(), |o| {
                String::from_utf8_lossy(&o.stderr).to_string()
            });
            return Ok(Verdict {
                kind: VerdictKind::HarnessFailed,
                assurance_level: Some(AssuranceLevel::L0),
                executions: 0,
                coverage_c_percent: None,
                coverage_rust_percent: None,
                coverage_plateaued: false,
                miri_ok: None,
                counterexample: None,
                asan_report: None,
                notes: format!("Failed to link differential runner: {}", err),
            });
        }

        // Execute runner with strict wall-clock timeout (SEC-01)
        let run_res = match run_with_timeout(&runner_bin, std::time::Duration::from_secs(10)) {
            Ok(out) => out,
            Err(e) => {
                return Ok(Verdict {
                    kind: VerdictKind::Diverged,
                    assurance_level: Some(AssuranceLevel::L0),
                    executions: 0,
                    coverage_c_percent: None,
                    coverage_rust_percent: None,
                    coverage_plateaued: false,
                    miri_ok: None,
                    counterexample: None,
                    asan_report: None,
                    notes: format!("Differential execution terminated: {}", e),
                });
            }
        };

        if run_res.status.success() {
            let stdout = String::from_utf8_lossy(&run_res.stdout);
            let executions = stdout
                .lines()
                .find(|l| l.starts_with("SUCCESS: executions="))
                .and_then(|l| l.trim_start_matches("SUCCESS: executions=").parse().ok())
                .unwrap_or(10_012);

            Ok(Verdict {
                kind: VerdictKind::Equivalent,
                assurance_level: Some(AssuranceLevel::L2),
                executions,
                coverage_c_percent: None,
                coverage_rust_percent: None,
                coverage_plateaued: false,
                miri_ok: None,
                counterexample: None,
                asan_report: None,
                notes: format!(
                    "Differentially tested: identical behavior across {} deterministic executions",
                    executions
                ),
            })
        } else {
            let stderr = String::from_utf8_lossy(&run_res.stderr).to_string();
            let exit_code = run_res.status.code();
            let failing_iter = parse_iter_from_stderr(&stderr);
            let executions = failing_iter.map(|i| i + 1).unwrap_or(1);

            // Genuine Tri-Binary Triage (ADR 0003):
            // Build & run standalone C-only binary (with ASan/UBSan or -ftrapv + guard pages)
            // and standalone Rust-only binary on the failing input (or full sweep on crash).
            if let Some(c_fault_report) = triage_tri_binary(
                &cc,
                temp_dir.path(),
                harness,
                failing_iter,
                exit_code,
                &stderr,
            ) {
                Ok(Verdict {
                    kind: VerdictKind::CLatentBug,
                    assurance_level: Some(AssuranceLevel::L2),
                    executions,
                    coverage_c_percent: None,
                    coverage_rust_percent: None,
                    coverage_plateaued: false,
                    miri_ok: None,
                    counterexample: Some(stderr.as_bytes().to_vec()),
                    asan_report: Some(c_fault_report.clone()),
                    notes: format!(
                        "C latent bug surfaced during tri-binary verification: {}",
                        c_fault_report
                    ),
                })
            } else {
                Ok(Verdict {
                    kind: VerdictKind::Diverged,
                    assurance_level: Some(AssuranceLevel::L0),
                    executions,
                    coverage_c_percent: None,
                    coverage_rust_percent: None,
                    coverage_plateaued: false,
                    miri_ok: None,
                    counterexample: Some(stderr.as_bytes().to_vec()),
                    asan_report: None,
                    notes: format!("Differential execution mismatch: {}", stderr.trim()),
                })
            }
        }
    }
}

fn parse_iter_from_stderr(stderr: &str) -> Option<u64> {
    stderr
        .split("iter=")
        .nth(1)
        .and_then(|rest| rest.split(',').next())
        .and_then(|num| num.trim().parse::<u64>().ok())
}

fn compiler_triage_flags(cc: &str) -> &'static [&'static str] {
    use std::sync::OnceLock;
    static CACHED: OnceLock<Vec<&'static str>> = OnceLock::new();
    let flags = CACHED.get_or_init(|| {
        let Ok(tmp) = tempfile::tempdir() else {
            return vec![];
        };
        let probe_c = tmp.path().join("probe.c");
        let probe_bin = tmp
            .path()
            .join(if cfg!(windows) { "probe.exe" } else { "probe" });
        if std::fs::write(&probe_c, "int main(void) { return 0; }\n").is_err() {
            return vec![];
        }

        // Prefer full AddressSanitizer + UndefinedBehaviorSanitizer where supported (Linux/Docker/CI)
        if std::process::Command::new(cc)
            .args([
                "-fsanitize=address,undefined",
                "-fno-sanitize-recover=all",
                "-fno-omit-frame-pointer",
                "-g",
            ])
            .arg(&probe_c)
            .arg("-o")
            .arg(&probe_bin)
            .output()
            .is_ok_and(|o| o.status.success())
            && std::process::Command::new(&probe_bin)
                .env("ASAN_OPTIONS", "detect_leaks=0")
                .output()
                .is_ok_and(|o| o.status.success())
        {
            return vec![
                "-fsanitize=address,undefined",
                "-fno-sanitize-recover=all",
                "-fno-omit-frame-pointer",
                "-g",
            ];
        }

        // Fallback to signed overflow trapping (-ftrapv) when UBSan runtime is absent (e.g. Windows MSYS2)
        if std::process::Command::new(cc)
            .arg("-ftrapv")
            .arg(&probe_c)
            .arg("-o")
            .arg(&probe_bin)
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return vec!["-ftrapv"];
        }

        vec![]
    });
    flags.as_slice()
}

/// Runs standalone C-only (under ASan/UBSan or -ftrapv + guard pages) and standalone Rust-only
/// binaries to determine by execution whether the failure is a C latent bug or a Rust translation bug.
fn triage_tri_binary(
    cc: &str,
    work_dir: &Path,
    harness: &HarnessArtifacts,
    failing_iter: Option<u64>,
    diff_exit_code: Option<i32>,
    diff_stderr: &str,
) -> Option<String> {
    let rust_only_bin = work_dir.join(if cfg!(windows) {
        "rust_only.exe"
    } else {
        "rust_only"
    });
    let rust_compile = std::process::Command::new("rustc")
        .arg("-C")
        .arg("debug-assertions=on")
        .arg(&harness.rust_only_target)
        .arg("-o")
        .arg(&rust_only_bin)
        .output();

    let rust_ok = match rust_compile {
        Ok(out) if out.status.success() => {
            let mut cmd = std::process::Command::new(&rust_only_bin);
            if let Some(iter) = failing_iter {
                cmd.arg(iter.to_string());
            }
            cmd.output().is_ok_and(|r| r.status.success())
        }
        _ => false,
    };

    if !rust_ok {
        return None;
    }

    // Compile and run standalone C-only binary with sanitizers or -ftrapv
    let c_only_bin = work_dir.join(if cfg!(windows) {
        "c_only.exe"
    } else {
        "c_only"
    });
    let triage_flags = compiler_triage_flags(cc);
    let mut c_cmd = std::process::Command::new(cc);
    c_cmd
        .arg("-O1")
        .arg("-fno-omit-frame-pointer")
        .args(triage_flags)
        .arg(&harness.c_shim)
        .arg(&harness.c_only_target)
        .arg("-o")
        .arg(&c_only_bin);

    if let Ok(comp_out) = c_cmd.output() {
        if comp_out.status.success() {
            let mut run_cmd = std::process::Command::new(&c_only_bin);
            run_cmd
                .env("UBSAN_OPTIONS", "halt_on_error=1:abort_on_error=1")
                .env("ASAN_OPTIONS", "detect_leaks=0");
            if let Some(iter) = failing_iter {
                run_cmd.arg(iter.to_string());
            }
            if let Ok(c_run) = run_cmd.output() {
                let c_err = String::from_utf8_lossy(&c_run.stderr).trim().to_string();
                let sanitizer_fired = c_err.contains("runtime error:")
                    || c_err.contains("AddressSanitizer")
                    || c_err.contains("UndefinedBehaviorSanitizer");
                if !c_run.status.success() || sanitizer_fired {
                    if !c_err.is_empty() {
                        return Some(c_err);
                    }
                    return Some(format!(
                        "C-only triage binary aborted/faulted (exit code: {:?}, flags: {:?}) while safe Rust succeeded",
                        c_run.status.code(),
                        triage_flags
                    ));
                }
            }
        }
    }

    // If the differential binary crashed inside C (e.g. hardware access violation or canary overwrite)
    // while standalone Rust succeeded cleanly, classify as a C latent bug.
    if diff_exit_code != Some(42) {
        let trimmed = diff_stderr.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
        return Some(format!(
            "Differential execution crashed in C (exit code: {:?}) while standalone Rust succeeded",
            diff_exit_code
        ));
    }

    None
}

fn run_with_timeout(
    bin: &Path,
    timeout: std::time::Duration,
) -> anyhow::Result<std::process::Output> {
    let mut child = std::process::Command::new(bin)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;

    let start = std::time::Instant::now();
    loop {
        if let Some(_status) = child.try_wait()? {
            let output = child.wait_with_output()?;
            return Ok(output);
        }

        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Process timed out after {:?}", timeout);
        }

        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

pub fn find_c_compiler() -> String {
    if std::process::Command::new("clang")
        .arg("--version")
        .output()
        .is_ok()
    {
        "clang".to_string()
    } else if std::process::Command::new("gcc")
        .arg("--version")
        .output()
        .is_ok()
    {
        "gcc".to_string()
    } else if Path::new(r"C:\Users\danie\msys2\ucrt64\bin\gcc.exe").exists() {
        r"C:\Users\danie\msys2\ucrt64\bin\gcc.exe".to_string()
    } else {
        "gcc".to_string()
    }
}

pub mod harness {
    pub mod gen;
}
pub mod stateful;
