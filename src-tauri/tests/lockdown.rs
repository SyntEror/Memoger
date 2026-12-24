//! The security posture is configuration, so it is pinned by tests.

fn conf() -> serde_json::Value {
    serde_json::from_str(include_str!("../tauri.conf.json")).unwrap()
}

#[test]
fn webview_can_call_only_core_and_memoger_commands() {
    let cap: serde_json::Value =
        serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
    // Beyond the defaults, only what the window's own bar does: be dragged, minimize,
    // maximize or restore, and close. Nothing that moves, resizes, hides or opens windows.
    assert_eq!(
        cap["permissions"],
        serde_json::json!([
            "core:default",
            "core:window:allow-start-dragging",
            "core:window:allow-minimize",
            "core:window:allow-toggle-maximize",
            "core:window:allow-close"
        ])
    );
    assert_eq!(cap["windows"], serde_json::json!(["main"]));
}

#[test]
fn csp_allows_no_remote_origin() {
    let conf = conf();
    let csp = conf["app"]["security"]["csp"].as_str().expect("csp must be set");
    assert!(csp.contains("default-src 'self'"));
    for origin in csp.split_whitespace().filter(|t| t.starts_with("http")) {
        assert_eq!(origin.trim_end_matches(';'), "http://ipc.localhost");
    }
}

#[test]
fn dev_csp_reaches_only_this_machine() {
    let conf = conf();
    let csp = conf["app"]["security"]["devCsp"].as_str().expect("devCsp must be set");
    for origin in csp.split_whitespace().filter(|t| t.starts_with("http") || t.starts_with("ws")) {
        let origin = origin.trim_end_matches(';');
        assert!(
            ["http://ipc.localhost", "http://localhost:1420", "ws://localhost:1420"].contains(&origin),
            "{origin} is not this machine"
        );
    }
}

#[test]
fn no_network_or_general_file_plugins() {
    let manifest = include_str!("../Cargo.toml");
    for banned in ["tauri-plugin-http", "tauri-plugin-shell", "tauri-plugin-fs",
                   "tauri-plugin-dialog", "reqwest"] {
        assert!(!manifest.contains(banned), "{banned} must not be a dependency");
    }
}
