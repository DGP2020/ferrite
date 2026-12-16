use ferrite::analyze::Analyzer;

#[test]
fn features_detects_loops_and_pointers() {
    let body = r#"
    int compute(int x) {
        int sum = 0;
        for (int i = 0; i < x; i++) {
            sum += i;
        }
        return sum;
    }
    "#;

    let fv = Analyzer::features(body, 0);
    assert!(fv.has_loops, "should detect for loop");
    assert!(!fv.has_pointers, "should not have pointers");
    assert!(fv.harnessable, "scalar loop function is harnessable");
}

#[test]
fn features_harnessable_for_pointer_buffer_functions() {
    // Buffer function using pointer arithmetic (no brackets '[' and no 'char *')
    let body = r#"
    int sum_bytes(const uint8_t *buf, size_t len) {
        int sum = 0;
        for (size_t i = 0; i < len; ++i) {
            sum += *(buf + i);
        }
        return sum;
    }
    "#;

    let fv = Analyzer::features(body, 0);
    assert!(fv.has_pointers, "should detect pointer");
    assert!(fv.has_loops, "should detect loop");
    assert!(
        fv.harnessable,
        "pointer-length buffer functions must be harnessable per verification engine specs"
    );
}

#[test]
fn analyze_file_extracts_callees_and_planner_orders_bottom_up() {
    use ferrite::plan::Planner;
    let tmp = tempfile::tempdir().expect("tempdir");
    let c_path = tmp.path().join("deps.c");
    std::fs::write(
        &c_path,
        r#"
int outer(int x) {
    return helper(x) + 1;
}

int helper(int y) {
    return y * 2;
}
"#,
    )
    .expect("write deps.c");

    let analyzer = Analyzer;
    let units = analyzer.analyze_file(&c_path).expect("analyze deps.c");
    assert_eq!(units.len(), 2);

    let outer = units.iter().find(|u| u.name == "outer").expect("outer");
    assert!(
        outer.callees.contains(&"fn_helper".to_string()),
        "Expected outer callees to include fn_helper, got {:?}",
        outer.callees
    );

    let ordered = Planner::order(units);
    let pos_helper = ordered.iter().position(|u| u.name == "helper").unwrap();
    let pos_outer = ordered.iter().position(|u| u.name == "outer").unwrap();
    assert!(pos_helper < pos_outer);
}
