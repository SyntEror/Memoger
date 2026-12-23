pub fn run() {
    tauri::Builder::default()
        // Registered for Rust-side use only ("Open in File Explorer"). The webview gets no permission for it.
        .plugin(tauri_plugin_opener::init())
        .run(tauri::generate_context!())
        .expect("error while running Memoger");
}
