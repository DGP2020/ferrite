//! C semantic analysis and migration unit extraction (ADR 0002 & ADR 0007).

use crate::models::{FeatureVector, MigrationUnit, UnitStatus};
use std::path::Path;

pub struct Analyzer;

impl Analyzer {
    /// Walk a C source tree or file and return extracted MigrationUnits.
    pub fn analyze_dir(&self, root: &Path) -> anyhow::Result<Vec<MigrationUnit>> {
        let mut units = Vec::new();
        if root.is_file() {
            if let Some(ext) = root.extension() {
                if ext == "c" || ext == "h" {
                    units.extend(self.analyze_file(root)?);
                }
            }
        } else if root.is_dir() {
            for entry in walkdir(root)? {
                if let Some(ext) = entry.extension() {
                    if ext == "c" {
                        units.extend(self.analyze_file(&entry)?);
                    }
                }
            }
        }

        // Cross-file call-graph resolution across directory
        let defined_names: std::collections::HashSet<String> =
            units.iter().map(|u| u.name.clone()).collect();
        for unit in &mut units {
            let callees = extract_callees(&unit.source_body, &unit.name, &defined_names);
            unit.features.callee_count = callees.len() as u32;
            unit.callees = callees;
        }

        Ok(units)
    }

    /// Extract migration units from a single C source file.
    /// Uses `clang -Xclang -ast-dump=json` when `clang` is available, with lexical fallback.
    pub fn analyze_file(&self, path: &Path) -> anyhow::Result<Vec<MigrationUnit>> {
        let content = std::fs::read_to_string(path)?;
        if let Some(clang_units) = Self::analyze_file_with_clang(path, &content) {
            if !clang_units.is_empty() {
                return Ok(clang_units);
            }
        }
        Self::analyze_file_lexical(path, &content)
    }

    fn analyze_file_with_clang(path: &Path, content: &str) -> Option<Vec<MigrationUnit>> {
        let mut cmd = std::process::Command::new("clang");
        cmd.arg("-Xclang")
            .arg("-ast-dump=json")
            .arg("-fsyntax-only");
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                cmd.arg("-I").arg(parent);
            }
        }
        let output = cmd.arg(path).output().ok()?;
        if !output.status.success() {
            return None;
        }

        let ast: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
        let inner = ast.get("inner")?.as_array()?;
        let mut units = Vec::new();
        let target_canon = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let mut in_target_file = true;

        for node in inner {
            if let Some(file) = node
                .get("loc")
                .and_then(|l| l.get("file"))
                .and_then(|f| f.as_str())
                .or_else(|| {
                    node.get("range")
                        .and_then(|r| r.get("begin"))
                        .and_then(|b| b.get("file"))
                        .and_then(|f| f.as_str())
                })
            {
                let node_fname = Path::new(file)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(file);
                in_target_file = target_canon.is_empty() || node_fname == target_canon;
            }

            if !in_target_file {
                continue;
            }
            if node.get("kind").and_then(|k| k.as_str()) != Some("FunctionDecl") {
                continue;
            }
            if node.get("isImplicit").and_then(|b| b.as_bool()) == Some(true) {
                continue;
            }

            let Some(fn_inner) = node.get("inner").and_then(|v| v.as_array()) else {
                continue;
            };
            let has_body = fn_inner
                .iter()
                .any(|c| c.get("kind").and_then(|k| k.as_str()) == Some("CompoundStmt"));
            if !has_body {
                continue;
            }

            let begin_off = node
                .get("range")
                .and_then(|r| r.get("begin"))
                .and_then(|b| b.get("offset"))
                .and_then(|o| o.as_u64())? as usize;
            let end_off = node
                .get("range")
                .and_then(|r| r.get("end"))
                .and_then(|e| e.get("offset"))
                .and_then(|o| o.as_u64())? as usize;

            if begin_off >= content.len() || end_off < begin_off {
                continue;
            }
            let slice_end = (end_off + 1).min(content.len());
            let body = content[begin_off..slice_end].to_string();
            let line_num = content[..begin_off].lines().count() + 1;

            let sig_part = body.split('{').next()?.trim();
            let Some((fn_name, rust_contract)) = parse_c_signature(sig_part) else {
                continue;
            };

            let mut callees = Vec::new();
            collect_clang_callees(node, &fn_name, &mut callees);
            let ast_nodes = count_clang_ast_nodes(node);
            let mut features = Self::features(&body, callees.len());
            features.ast_node_count = ast_nodes;

            units.push(MigrationUnit {
                id: format!("fn_{}", fn_name),
                name: fn_name,
                signature: sig_part.to_string(),
                rust_contract_sig: rust_contract,
                source_ref: format!("{}:{}", path.display(), line_num),
                source_body: body,
                callees,
                features,
                status: UnitStatus::Analyzed,
                assurance_level: None,
            });
        }

        Some(units)
    }

    fn analyze_file_lexical(path: &Path, content: &str) -> anyhow::Result<Vec<MigrationUnit>> {
        let mut units = Vec::new();
        let mut lines = content.lines().enumerate().peekable();
        while let Some((line_idx, line)) = lines.next() {
            let trimmed = line.trim();
            if trimmed.is_empty()
                || trimmed.starts_with("//")
                || trimmed.starts_with('#')
                || trimmed.starts_with("/*")
            {
                continue;
            }

            // Look for function header, e.g. "int clamp(int val, int min, int max)"
            if trimmed.contains('(')
                && (trimmed.ends_with('{')
                    || lines
                        .peek()
                        .is_some_and(|(_, next)| next.trim().starts_with('{')))
            {
                let sig_part = if trimmed.ends_with('{') {
                    trimmed.trim_end_matches('{').trim()
                } else {
                    trimmed
                };

                if let Some((fn_name, rust_contract)) = parse_c_signature(sig_part) {
                    // Collect body until closing brace
                    let mut body_lines = vec![line.to_string()];
                    let mut brace_depth = 0;
                    if line.contains('{') {
                        brace_depth += line.matches('{').count() as i32;
                    }
                    if line.contains('}') {
                        brace_depth -= line.matches('}').count() as i32;
                    }

                    while brace_depth > 0 || body_lines.len() == 1 {
                        if let Some((_, next_line)) = lines.next() {
                            if next_line.contains('{') {
                                brace_depth += next_line.matches('{').count() as i32;
                            }
                            if next_line.contains('}') {
                                brace_depth -= next_line.matches('}').count() as i32;
                            }
                            body_lines.push(next_line.to_string());
                            if brace_depth <= 0 && body_lines.len() > 1 {
                                break;
                            }
                        } else {
                            break;
                        }
                    }

                    let body = body_lines.join("\n");
                    let features = Self::features(&body, 0);

                    units.push(MigrationUnit {
                        id: format!("fn_{}", fn_name),
                        name: fn_name,
                        signature: sig_part.to_string(),
                        rust_contract_sig: rust_contract,
                        source_ref: format!("{}:{}", path.display(), line_idx + 1),
                        source_body: body,
                        callees: vec![],
                        features,
                        status: UnitStatus::Analyzed,
                        assurance_level: None,
                    });
                }
            }
        }

        // Intra-file call-graph extraction
        let defined_names: std::collections::HashSet<String> =
            units.iter().map(|u| u.name.clone()).collect();
        for unit in &mut units {
            let callees = extract_callees(&unit.source_body, &unit.name, &defined_names);
            unit.features.callee_count = callees.len() as u32;
            unit.callees = callees;
        }

        Ok(units)
    }

    /// Derive the feature vector the plan stage and harness generator consume.
    pub fn features(body: &str, callee_count: usize) -> FeatureVector {
        let line_count = body.lines().count() as u32;
        let pointer_op_count = body.matches('*').count() as u32;
        let has_pointers = pointer_op_count > 0;
        let has_strings = body.contains("char *") || body.contains("char*");
        let has_loops = body.contains("for") || body.contains("while") || body.contains("goto");

        let has_buffer_indicators = body.contains('[')
            || body.contains("len")
            || body.contains("size")
            || body.contains("count")
            || body.contains("buf")
            || body.contains("size_t");

        let buffer_length_pairs = u32::from(has_pointers && has_buffer_indicators);
        let has_out_params = has_pointers
            && (body.contains("out") || body.contains("*out") || body.contains("*res"));

        let harnessable = !has_pointers || has_strings || has_buffer_indicators;

        FeatureVector {
            pointer_op_count,
            buffer_length_pairs,
            ast_node_count: body.chars().count() as u32 / 4,
            line_count,
            has_loops,
            has_pointers,
            has_strings,
            has_out_params,
            harnessable,
            callee_count: callee_count as u32,
            ..Default::default()
        }
    }
}

fn collect_clang_callees(node: &serde_json::Value, self_name: &str, callees: &mut Vec<String>) {
    if node.get("kind").and_then(|k| k.as_str()) == Some("CallExpr") {
        if let Some(inner) = node.get("inner").and_then(|v| v.as_array()) {
            for child in inner {
                if let Some(name) = find_decl_ref_name(child) {
                    if name != self_name {
                        let name_str = name.to_string();
                        if !callees.contains(&name_str) {
                            callees.push(name_str);
                        }
                    }
                    break;
                }
            }
        }
    }
    if let Some(inner) = node.get("inner").and_then(|v| v.as_array()) {
        for child in inner {
            collect_clang_callees(child, self_name, callees);
        }
    }
}

fn find_decl_ref_name(node: &serde_json::Value) -> Option<&str> {
    if node.get("kind").and_then(|k| k.as_str()) == Some("DeclRefExpr") {
        return node
            .get("referencedDecl")
            .and_then(|d| d.get("name"))
            .and_then(|n| n.as_str());
    }
    if let Some(inner) = node.get("inner").and_then(|v| v.as_array()) {
        for child in inner {
            if let Some(name) = find_decl_ref_name(child) {
                return Some(name);
            }
        }
    }
    None
}

fn count_clang_ast_nodes(node: &serde_json::Value) -> u32 {
    let mut count = 1u32;
    if let Some(inner) = node.get("inner").and_then(|v| v.as_array()) {
        for child in inner {
            count = count.saturating_add(count_clang_ast_nodes(child));
        }
    }
    count
}

fn walkdir(dir: &Path) -> anyhow::Result<Vec<std::path::PathBuf>> {
    let mut files = Vec::new();
    if dir.is_dir() {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                files.extend(walkdir(&path)?);
            } else {
                files.push(path);
            }
        }
    }
    Ok(files)
}

/// Helper that parses basic C signature and produces the idiomatic Rust signature contract.
pub fn parse_c_signature(sig: &str) -> Option<(String, String)> {
    let paren_start = sig.find('(')?;
    let paren_end = sig.rfind(')')?;

    let left = sig[..paren_start].trim();
    let fn_name = left.split_whitespace().last()?.trim_start_matches('*');

    let params_str = &sig[paren_start + 1..paren_end].trim();
    let mut rust_params: Vec<(String, String)> = Vec::new();

    if !params_str.is_empty() && *params_str != "void" {
        let raw_params: Vec<&str> = params_str.split(',').map(|s| s.trim()).collect();
        let mut i = 0;
        while i < raw_params.len() {
            let p = raw_params[i];
            let tokens: Vec<&str> = p.split_whitespace().collect();
            if tokens.len() >= 2 {
                let p_name = tokens.last().unwrap().trim_start_matches('*');
                let type_part = p[..p.rfind(p_name).unwrap_or(p.len())].trim();
                let is_pointer = p.contains('*');
                let is_const = type_part.contains("const");

                if is_pointer {
                    if type_part.contains("uint8_t") || type_part.contains("unsigned char") {
                        let slice_ty = if is_const { "&[u8]" } else { "&mut [u8]" };
                        rust_params.push((p_name.to_string(), slice_ty.to_string()));
                        // If next parameter is a companion length (`len`, `size`, `cap`, `n`), fold it into the slice
                        if i + 1 < raw_params.len() {
                            let next_p = raw_params[i + 1];
                            if !next_p.contains('*')
                                && (next_p.contains("size_t")
                                    || next_p.ends_with(" len")
                                    || next_p.ends_with(" cap")
                                    || next_p.ends_with(" size"))
                            {
                                i += 2;
                                continue;
                            }
                        }
                    } else if type_part.contains("char") {
                        rust_params.push((p_name.to_string(), "&str".to_string()));
                    } else {
                        // Reject unsafe pointer truncation to integer (CWE-197)
                        return None;
                    }
                } else {
                    let clean_type = type_part.replace("const", "").trim().to_string();
                    let rust_type = match clean_type.as_str() {
                        "int" | "int32_t" | "signed int" => "i32",
                        "unsigned" | "unsigned int" | "uint32_t" => "u32",
                        "int64_t" | "long" | "long long" => "i64",
                        "uint64_t" | "unsigned long" | "unsigned long long" => "u64",
                        "size_t" => "usize",
                        "uint8_t" | "unsigned char" => "u8",
                        "int8_t" | "signed char" => "i8",
                        "uint16_t" | "unsigned short" => "u16",
                        "int16_t" | "short" => "i16",
                        "float" => "f32",
                        "double" => "f64",
                        "bool" | "_Bool" => "bool",
                        _ => return None, // Do not silently coerce unknown types to i32
                    };
                    rust_params.push((p_name.to_string(), rust_type.to_string()));
                }
            }
            i += 1;
        }
    }

    let ret_type_c = left
        .rsplit_once(fn_name)?
        .0
        .replace("static", "")
        .replace("inline", "")
        .trim()
        .to_string();
    let rust_ret = if ret_type_c.contains('*') {
        return None; // Raw pointer returns wait for Phase 2
    } else {
        match ret_type_c.as_str() {
            "int" | "int32_t" | "signed int" => " -> i32",
            "unsigned" | "unsigned int" | "uint32_t" => " -> u32",
            "int64_t" | "long" | "long long" => " -> i64",
            "uint64_t" | "unsigned long" | "unsigned long long" => " -> u64",
            "size_t" => " -> usize",
            "uint8_t" | "unsigned char" => " -> u8",
            "uint16_t" | "unsigned short" => " -> u16",
            "int16_t" | "short" => " -> i16",
            "float" => " -> f32",
            "double" => " -> f64",
            "bool" | "_Bool" => " -> bool",
            "void" => "",
            _ => return None,
        }
    };

    let formatted_params: Vec<String> = rust_params
        .into_iter()
        .map(|(n, t)| format!("{}: {}", n, t))
        .collect();
    let rust_contract = format!(
        "pub fn {}({}){}",
        fn_name,
        formatted_params.join(", "),
        rust_ret
    );
    Some((fn_name.to_string(), rust_contract))
}

/// Extracts callee function names called inside a C function body.
pub fn extract_callees(
    body: &str,
    current_fn: &str,
    defined_names: &std::collections::HashSet<String>,
) -> Vec<String> {
    let mut callees = Vec::new();
    let chars: Vec<char> = body.chars().collect();
    let len = chars.len();
    let mut i = 0;

    while i < len {
        // Skip string literals
        if chars[i] == '"' {
            i += 1;
            while i < len && chars[i] != '"' {
                if chars[i] == '\\' && i + 1 < len {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if i < len {
                i += 1;
            }
            continue;
        }

        // Skip character literals
        if chars[i] == '\'' {
            i += 1;
            while i < len && chars[i] != '\'' {
                if chars[i] == '\\' && i + 1 < len {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if i < len {
                i += 1;
            }
            continue;
        }

        // Skip comments
        if chars[i] == '/' && i + 1 < len {
            if chars[i + 1] == '/' {
                i += 2;
                while i < len && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            } else if chars[i + 1] == '*' {
                i += 2;
                while i + 1 < len && !(chars[i] == '*' && chars[i + 1] == '/') {
                    i += 1;
                }
                if i + 1 < len {
                    i += 2;
                }
                continue;
            }
        }

        // Identify word token
        if chars[i].is_ascii_alphabetic() || chars[i] == '_' {
            let start = i;
            while i < len && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let token: String = chars[start..i].iter().collect();

            // Check if followed by opening parenthesis '('
            let mut j = i;
            while j < len && chars[j].is_whitespace() {
                j += 1;
            }

            if j < len
                && chars[j] == '('
                && !is_c_keyword(&token)
                && token != current_fn
                && defined_names.contains(&token)
                && !callees.contains(&token)
            {
                callees.push(token);
            }
        } else {
            i += 1;
        }
    }

    callees
}

fn is_c_keyword(token: &str) -> bool {
    matches!(
        token,
        "if" | "while"
            | "for"
            | "switch"
            | "return"
            | "sizeof"
            | "typeof"
            | "alignof"
            | "alignas"
            | "defined"
            | "case"
            | "do"
            | "goto"
            | "else"
    )
}
