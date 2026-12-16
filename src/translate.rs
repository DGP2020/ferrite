//! LLM-based translation of MigrationUnits (ADR 0004 & ADR 0010).

use std::sync::Arc;
use syn::visit::Visit;

use crate::models::{Attempt, CompileResult, MigrationUnit, Stage, Tokens, Verdict, VerdictKind};
use crate::policy::ModelPolicy;
use crate::provider::{CompletionRequest, LlmProvider};
use crate::verify::Verifier;

pub struct TranslationOutcome {
    pub attempt: Attempt,
    pub verdict: Verdict,
    pub attempt_count: u32,
    pub total_tokens: Option<Tokens>,
    pub total_cost_usd: f64,
    pub total_latency_ms: u64,
    pub unsafe_line_count: u32,
}

pub struct Translator<P: ModelPolicy> {
    policy: P,
    provider: Arc<dyn LlmProvider>,
}

impl<P: ModelPolicy> Translator<P> {
    pub fn new(policy: P, provider: Arc<dyn LlmProvider>) -> Self {
        Self { policy, provider }
    }

    /// Produce a single translation attempt for a migration unit.
    pub fn translate_one(
        &self,
        unit: &MigrationUnit,
        history: &[Attempt],
    ) -> anyhow::Result<Attempt> {
        let stage = if history.is_empty() {
            Stage::Translate
        } else {
            Stage::Repair
        };
        let tier = self.policy.select(unit, stage, history);
        let prompt = if let Some(prev) = history.last() {
            let err_summary = if !prev.compile_result.ok {
                prev.compile_result.errors.join("\n")
            } else if let Some(ref v) = prev.verdict {
                v.notes.clone()
            } else {
                "Previous attempt failed verification".to_string()
            };
            self.build_repair_prompt(unit, &prev.rust_code, &err_summary)
        } else {
            self.build_prompt(unit)
        };
        let prompt_hash = format!("{:x}", sha2::Sha256::digest(prompt.as_bytes()));

        let req = CompletionRequest {
            function_name: Some(unit.name.clone()),
            prompt,
            model: None,
            temperature: 0.0,
            max_tokens: 2048,
        };
        let completion = self.provider.complete_request(&req)?;
        let raw_response = completion.text;
        let latency_ms = completion.latency_ms;
        let tokens = completion.tokens;
        let cost_usd = completion.cost_usd;

        // Extract fenced ```rust ... ``` code block (ADR 0010)
        let extracted_code = extract_rust_code(&raw_response)?;

        // Validate syntax, signature contract, and zero-unsafe policy using `syn` (ADR 0010)
        let (contract_ok, unsafe_count, contract_err) =
            validate_rust_contract(&extracted_code, &unit.name, &unit.rust_contract_sig)?;
        if !contract_ok || unsafe_count > 0 {
            let mut errors = Vec::new();
            if let Some(msg) = contract_err {
                errors.push(msg);
            }
            if unsafe_count > 0 {
                errors.push(format!(
                    "Rejected by AST safety policy: found {} unsafe block/fn item(s) in '{}'",
                    unsafe_count, unit.name
                ));
            }
            if errors.is_empty() {
                errors.push(format!(
                    "Generated code did not contain function matching contract '{}'",
                    unit.rust_contract_sig
                ));
            }
            return Ok(Attempt {
                id: uuid(),
                function_id: unit.id.clone(),
                tier,
                stage,
                prompt_hash,
                rust_code: extracted_code,
                compile_result: CompileResult {
                    ok: false,
                    errors,
                    warnings: vec![],
                },
                fuzz_result: None,
                verdict: None,
                tokens,
                cost_usd: Some(cost_usd),
                latency_ms: Some(latency_ms),
                attempt_number: history.len() as u32 + 1,
            });
        }

        // Run compile gate (rustc lib check)
        let compile_result = check_rust_compiles(&extracted_code)?;

        Ok(Attempt {
            id: uuid(),
            function_id: unit.id.clone(),
            tier,
            stage,
            prompt_hash,
            rust_code: extracted_code,
            compile_result,
            fuzz_result: None,
            verdict: None,
            tokens,
            cost_usd: Some(cost_usd),
            latency_ms: Some(latency_ms),
            attempt_number: history.len() as u32 + 1,
        })
    }

    /// Translate and verify a MigrationUnit with counterexample/compile-error repair retries (ADR 0008).
    pub fn translate_and_verify(
        &self,
        unit: &MigrationUnit,
        verifier: &Verifier,
        max_repairs: u32,
    ) -> anyhow::Result<TranslationOutcome> {
        let mut history: Vec<Attempt> = Vec::new();
        let mut total_cost = 0.0f64;
        let mut total_latency = 0u64;
        let mut total_prompt = 0u64;
        let mut total_completion = 0u64;
        let mut any_tokens = false;

        for attempt_idx in 0..=max_repairs {
            let mut attempt = self.translate_one(unit, &history)?;
            total_cost += attempt.cost_usd.unwrap_or(0.0);
            total_latency += attempt.latency_ms.unwrap_or(0);
            if let Some(ref t) = attempt.tokens {
                any_tokens = true;
                total_prompt += t.prompt;
                total_completion += t.completion;
            }

            if !attempt.compile_result.ok {
                let err_notes = attempt.compile_result.errors.join("\n");
                let verdict = Verdict {
                    kind: VerdictKind::CompileFailed,
                    assurance_level: None,
                    executions: 0,
                    coverage_c_percent: None,
                    coverage_rust_percent: None,
                    coverage_plateaued: false,
                    miri_ok: None,
                    counterexample: None,
                    asan_report: None,
                    notes: err_notes,
                };
                attempt.verdict = Some(verdict.clone());
                if attempt_idx == max_repairs {
                    return Ok(TranslationOutcome {
                        attempt,
                        verdict,
                        attempt_count: attempt_idx + 1,
                        total_tokens: any_tokens.then_some(Tokens {
                            prompt: total_prompt,
                            completion: total_completion,
                            total: total_prompt + total_completion,
                        }),
                        total_cost_usd: total_cost,
                        total_latency_ms: total_latency,
                        unsafe_line_count: 0,
                    });
                }
                history.push(attempt);
                continue;
            }

            let (_, unsafe_count) = validate_rust_ast(&attempt.rust_code, &unit.name)?;
            let verdict = verifier.verify(unit, &attempt.rust_code)?;
            attempt.verdict = Some(verdict.clone());

            let done = matches!(
                verdict.kind,
                VerdictKind::Equivalent | VerdictKind::CLatentBug | VerdictKind::HarnessFailed
            );
            if done || attempt_idx == max_repairs {
                return Ok(TranslationOutcome {
                    attempt,
                    verdict,
                    attempt_count: attempt_idx + 1,
                    total_tokens: any_tokens.then_some(Tokens {
                        prompt: total_prompt,
                        completion: total_completion,
                        total: total_prompt + total_completion,
                    }),
                    total_cost_usd: total_cost,
                    total_latency_ms: total_latency,
                    unsafe_line_count: unsafe_count,
                });
            }

            // Reproduction check gate (ADR 0008): only trigger repair if counterexample evidence exists
            if verdict.counterexample.is_none() {
                return Ok(TranslationOutcome {
                    attempt,
                    verdict,
                    attempt_count: attempt_idx + 1,
                    total_tokens: any_tokens.then_some(Tokens {
                        prompt: total_prompt,
                        completion: total_completion,
                        total: total_prompt + total_completion,
                    }),
                    total_cost_usd: total_cost,
                    total_latency_ms: total_latency,
                    unsafe_line_count: unsafe_count,
                });
            }

            history.push(attempt);
        }

        unreachable!("loop always returns on attempt_idx == max_repairs")
    }

    pub fn build_repair_prompt(
        &self,
        unit: &MigrationUnit,
        previous_code: &str,
        failure_reason: &str,
    ) -> String {
        format!(
            r#"Your previous Rust translation of `{name}` failed verification. Repair it.

C Signature:
{c_sig}

C Body:
{c_body}

Target Rust Signature Contract:
{rust_contract}

Previous Attempt:
```rust
{previous_code}
```

Failure / Counterexample:
{failure_reason}

Instructions:
1. Fix the semantic or compiler error while keeping the function 100% safe, idiomatic Rust.
2. Avoid `unsafe` blocks and match the exact Target Rust Signature Contract.
3. Return ONLY a single ```rust ... ``` code block.
"#,
            name = unit.name,
            c_sig = unit.signature,
            c_body = unit.source_body,
            rust_contract = unit.rust_contract_sig,
            previous_code = previous_code,
            failure_reason = failure_reason,
        )
    }

    pub fn build_prompt(&self, unit: &MigrationUnit) -> String {
        format!(
            r#"You are an expert systems programmer translating C code to idiomatic, safe Rust.

C Signature:
{c_sig}

C Body:
{c_body}

Target Rust Signature Contract:
{rust_contract}

Instructions:
1. Translate the function into 100% safe, idiomatic Rust.
2. Avoid `unsafe` blocks. Do not use raw pointers.
3. Return ONLY a single ```rust ... ``` code block containing the function definition.
4. Do not include extra conversational text.
"#,
            c_sig = unit.signature,
            c_body = unit.source_body,
            rust_contract = unit.rust_contract_sig,
        )
    }
}

use sha2::Digest;

/// Extracts the Rust code snippet enclosed in ```rust ... ``` or ``` ... ```
pub fn extract_rust_code(response: &str) -> anyhow::Result<String> {
    if let Some(start) = response.find("```rust") {
        let code_start = start + 7;
        if let Some(end) = response[code_start..].find("```") {
            return Ok(response[code_start..code_start + end].trim().to_string());
        }
    } else if let Some(start) = response.find("```") {
        let code_start = start + 3;
        if let Some(end) = response[code_start..].find("```") {
            return Ok(response[code_start..code_start + end].trim().to_string());
        }
    }

    // If no fence, assume entire response is code if it starts with 'pub fn' or 'fn'
    if response.trim().starts_with("pub fn") || response.trim().starts_with("fn") {
        return Ok(response.trim().to_string());
    }

    anyhow::bail!("No markdown code block found in LLM response")
}

struct AstVisitor {
    expected_fn_name: String,
    found_expected_fn: bool,
    unsafe_count: u32,
}

impl<'ast> Visit<'ast> for AstVisitor {
    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        if node.sig.ident == self.expected_fn_name {
            self.found_expected_fn = true;
        }
        if node.sig.unsafety.is_some() {
            self.unsafe_count += 1;
        }
        syn::visit::visit_item_fn(self, node);
    }

    fn visit_expr_unsafe(&mut self, node: &'ast syn::ExprUnsafe) {
        self.unsafe_count += 1;
        syn::visit::visit_expr_unsafe(self, node);
    }
}

/// Parses the code with `syn` to check validity and audit unsafe usage (ADR 0010).
pub fn validate_rust_ast(code: &str, expected_name: &str) -> anyhow::Result<(bool, u32)> {
    let file = syn::parse_file(code)?;
    let mut visitor = AstVisitor {
        expected_fn_name: expected_name.to_string(),
        found_expected_fn: false,
        unsafe_count: 0,
    };
    visitor.visit_file(&file);

    Ok((visitor.found_expected_fn, visitor.unsafe_count))
}

/// Validates function name, `pub` visibility, parameter types, return type, and unsafe count against `expected_contract_sig`.
pub fn validate_rust_contract(
    code: &str,
    expected_name: &str,
    expected_contract_sig: &str,
) -> anyhow::Result<(bool, u32, Option<String>)> {
    let file = match syn::parse_file(code) {
        Ok(f) => f,
        Err(e) => return Ok((false, 0, Some(format!("Rust syntax parse error: {}", e)))),
    };

    let mut visitor = AstVisitor {
        expected_fn_name: expected_name.to_string(),
        found_expected_fn: false,
        unsafe_count: 0,
    };
    visitor.visit_file(&file);

    if !visitor.found_expected_fn {
        return Ok((
            false,
            visitor.unsafe_count,
            Some(format!(
                "Generated code did not contain function '{}'",
                expected_name
            )),
        ));
    }

    if expected_contract_sig.trim().is_empty() {
        return Ok((true, visitor.unsafe_count, None));
    }

    let expected_fn: syn::ItemFn = match syn::parse_str(&format!("{} {{}}", expected_contract_sig))
    {
        Ok(f) => f,
        Err(_) => return Ok((true, visitor.unsafe_count, None)),
    };

    let actual_fn = file
        .items
        .iter()
        .find_map(|item| match item {
            syn::Item::Fn(f) if f.sig.ident == expected_name => Some(f),
            _ => None,
        })
        .expect("found_expected_fn was true");

    if !matches!(actual_fn.vis, syn::Visibility::Public(_)) {
        return Ok((
            false,
            visitor.unsafe_count,
            Some(format!("Function '{}' must be `pub`", expected_name)),
        ));
    }

    if actual_fn.sig.inputs.len() != expected_fn.sig.inputs.len() {
        return Ok((
            false,
            visitor.unsafe_count,
            Some(format!(
                "Signature mismatch for '{}': expected {} parameter(s), got {}",
                expected_name,
                expected_fn.sig.inputs.len(),
                actual_fn.sig.inputs.len()
            )),
        ));
    }

    for (idx, (act_arg, exp_arg)) in actual_fn
        .sig
        .inputs
        .iter()
        .zip(expected_fn.sig.inputs.iter())
        .enumerate()
    {
        let (syn::FnArg::Typed(act_pat), syn::FnArg::Typed(exp_pat)) = (act_arg, exp_arg) else {
            return Ok((
                false,
                visitor.unsafe_count,
                Some("Unexpected `self` receiver in free function".to_string()),
            ));
        };
        let act_ty = quote::ToTokens::to_token_stream(&act_pat.ty).to_string();
        let exp_ty = quote::ToTokens::to_token_stream(&exp_pat.ty).to_string();
        if act_ty != exp_ty {
            return Ok((
                false,
                visitor.unsafe_count,
                Some(format!(
                    "Parameter {} type mismatch for '{}': expected `{}`, got `{}`",
                    idx, expected_name, exp_ty, act_ty
                )),
            ));
        }
    }

    let act_ret = quote::ToTokens::to_token_stream(&actual_fn.sig.output).to_string();
    let exp_ret = quote::ToTokens::to_token_stream(&expected_fn.sig.output).to_string();
    if act_ret != exp_ret {
        return Ok((
            false,
            visitor.unsafe_count,
            Some(format!(
                "Return type mismatch for '{}': expected `{}`, got `{}`",
                expected_name, exp_ret, act_ret
            )),
        ));
    }

    Ok((true, visitor.unsafe_count, None))
}

/// Runs `rustc --crate-type lib --emit=metadata` to confirm compilation.
pub fn check_rust_compiles(code: &str) -> anyhow::Result<CompileResult> {
    let temp_dir = tempfile::tempdir()?;
    let file_path = temp_dir.path().join("lib.rs");
    std::fs::write(&file_path, code)?;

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

fn uuid() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{:032x}", d)
}
