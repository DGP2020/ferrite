use ferrite::provider::{
    provider_from_env, CompletionRequest, LlmProvider, MockProvider, ReplayProvider,
};
use tempfile::tempdir;

#[test]
fn test_completion_request_and_shim_on_mock_provider() {
    let provider = MockProvider::new();

    // Legacy complete(&str) shim still works
    let text = provider.complete("clamp").expect("shim should succeed");
    assert!(text.contains("pub fn clamp"));

    // Extended complete_request(&CompletionRequest) returns structured Completion
    let req = CompletionRequest {
        function_name: Some("clamp".to_string()),
        prompt: "Translate clamp to Rust".to_string(),
        model: Some("replay-v1".to_string()),
        temperature: 0.0,
        max_tokens: 1024,
    };
    let comp = provider
        .complete_request(&req)
        .expect("complete_request should succeed");
    assert!(comp.text.contains("pub fn clamp"));
    assert_eq!(comp.cost_usd, 0.0);
}

#[test]
fn test_replay_provider_hit_and_miss() {
    let tmp = tempdir().expect("tempdir");
    let fixture_file = tmp.path().join("my_abs.rs.md");
    std::fs::write(
        &fixture_file,
        "```rust\npub fn my_abs(x: i32) -> i32 {\n    x.wrapping_abs()\n}\n```\n",
    )
    .expect("write fixture");

    let replay = ReplayProvider::new(tmp.path());

    // Hit via function_name in CompletionRequest
    let req = CompletionRequest {
        function_name: Some("my_abs".to_string()),
        prompt: "Translate my_abs".to_string(),
        model: None,
        temperature: 0.0,
        max_tokens: 512,
    };
    let comp = replay.complete_request(&req).expect("replay hit");
    assert!(comp.text.contains("pub fn my_abs"));
    assert_eq!(comp.cost_usd, 0.0);

    // Miss gives a clear error mentioning the missing file
    let miss_req = CompletionRequest {
        function_name: Some("nonexistent_fn".to_string()),
        prompt: "Translate nonexistent_fn".to_string(),
        model: None,
        temperature: 0.0,
        max_tokens: 512,
    };
    let err = replay
        .complete_request(&miss_req)
        .expect_err("missing fixture should error");
    let msg = err.to_string();
    assert!(
        msg.contains("nonexistent_fn.rs.md"),
        "Error message should mention missing fixture file, got: {}",
        msg
    );
}

#[test]
fn test_provider_from_env_selection() {
    let p_replay = provider_from_env(Some("replay")).expect("replay provider");
    assert_eq!(p_replay.name(), "replay");

    let p_mock = provider_from_env(Some("mock")).expect("mock provider");
    assert_eq!(p_mock.name(), "mock");
}

#[test]
fn test_openai_compat_provider_against_local_server() {
    use ferrite::provider::OpenAiCompatProvider;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local addr");

    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let body = r#"{
                "choices": [{
                    "message": {
                        "content": "```rust\npub fn add(a: i32, b: i32) -> i32 { a + b }\n```"
                    }
                }],
                "usage": {
                    "prompt_tokens": 25,
                    "completion_tokens": 15,
                    "total_tokens": 40
                }
            }"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    });

    let base_url = format!("http://{}", addr);
    let provider = OpenAiCompatProvider::new(&base_url, "test-api-key", "nemotron-super-49b")
        .with_budget_usd(1.0);

    let req = CompletionRequest {
        function_name: Some("add".to_string()),
        prompt: "Translate add".to_string(),
        model: None,
        temperature: 0.0,
        max_tokens: 256,
    };

    let comp = provider
        .complete_request(&req)
        .expect("HTTP request to local server should succeed");
    handle.join().expect("server thread join");

    assert!(comp.text.contains("pub fn add"));
    let tokens = comp.tokens.expect("usage tokens parsed");
    assert_eq!(tokens.prompt, 25);
    assert_eq!(tokens.completion, 15);
    assert_eq!(tokens.total, 40);
}

#[test]
fn test_openai_compat_provider_rejects_https_without_tls() {
    use ferrite::provider::OpenAiCompatProvider;
    let provider = OpenAiCompatProvider::new("https://api.example.com/v1", "k", "m");
    let req = CompletionRequest {
        function_name: Some("add".to_string()),
        prompt: "Translate add".to_string(),
        model: None,
        temperature: 0.0,
        max_tokens: 64,
    };
    let err = provider
        .complete_request(&req)
        .expect_err("https without TLS must error explicitly");
    assert!(err.to_string().contains("plain HTTP"));
}

#[test]
fn test_translator_rejects_unsafe_and_contract_mismatch_and_repairs_divergence() {
    use ferrite::models::{FeatureVector, MigrationUnit, UnitStatus};
    use ferrite::policy::CascadePolicy;
    use ferrite::translate::Translator;
    use ferrite::verify::Verifier;
    use std::sync::Arc;

    let tmp = tempdir().expect("tempdir");
    let replay_dir = tmp.path().join("replay");
    std::fs::create_dir_all(&replay_dir).expect("mkdir replay");

    let unit = MigrationUnit {
        id: "fn_inc".into(),
        name: "inc".into(),
        signature: "int inc(int x)".into(),
        rust_contract_sig: "pub fn inc(x: i32) -> i32".into(),
        source_ref: "inc.c:1".into(),
        source_body: "int inc(int x) { return x + 1; }".into(),
        callees: vec![],
        features: FeatureVector::default(),
        status: UnitStatus::Analyzed,
        assurance_level: None,
    };

    // 1. Reject unsafe Rust
    let unsafe_provider = Arc::new(MockProvider::new().with_response(
        "inc",
        "```rust\npub fn inc(x: i32) -> i32 { unsafe { x.wrapping_add(1) } }\n```",
    ));
    let unsafe_translator = Translator::new(CascadePolicy::default(), unsafe_provider);
    let unsafe_attempt = unsafe_translator
        .translate_one(&unit, &[])
        .expect("translate");
    assert!(!unsafe_attempt.compile_result.ok);
    assert!(unsafe_attempt
        .compile_result
        .errors
        .join("\n")
        .contains("unsafe"));

    // 2. Reject mismatched signature contract
    let bad_sig_provider = Arc::new(MockProvider::new().with_response(
        "inc",
        "```rust\npub fn inc(x: i64) -> i64 { x.wrapping_add(1) }\n```",
    ));
    let sig_translator = Translator::new(CascadePolicy::default(), bad_sig_provider);
    let sig_attempt = sig_translator.translate_one(&unit, &[]).expect("translate");
    assert!(!sig_attempt.compile_result.ok);
    assert!(sig_attempt
        .compile_result
        .errors
        .join("\n")
        .contains("Parameter 0 type mismatch"));

    // 3. Multi-attempt repair loop using ReplayProvider (.attempt1.rs.md -> .rs.md)
    std::fs::write(
        replay_dir.join("inc.attempt1.rs.md"),
        "```rust\npub fn inc(x: i32) -> i32 { x.wrapping_sub(1) }\n```\n",
    )
    .expect("write attempt1");
    std::fs::write(
        replay_dir.join("inc.rs.md"),
        "```rust\npub fn inc(x: i32) -> i32 { x.wrapping_add(1) }\n```\n",
    )
    .expect("write final");

    let replay = Arc::new(ReplayProvider::new(&replay_dir));
    let translator = Translator::new(CascadePolicy::default(), replay);
    let verifier = Verifier::new(tmp.path());
    let outcome = translator
        .translate_and_verify(&unit, &verifier, 2)
        .expect("repair loop succeeds");

    assert_eq!(outcome.attempt_count, 2);
    assert_eq!(
        outcome.verdict.kind,
        ferrite::models::VerdictKind::Equivalent
    );
}
