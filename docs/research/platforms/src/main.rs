#[cfg(target_os = "android")]
fn main() {
    compile_error!(
        "For Android, build with --manifest-path android/Cargo.toml or use --lib to check the shared UI."
    );
}

#[cfg(not(target_os = "android"))]
fn main() {
    #[cfg(target_family = "wasm")]
    let app = {
        gpui_kit::platform::web_init();
        gpui_kit::platform::single_threaded_web()
    };
    #[cfg(target_os = "ios")]
    let app = gpui_platform::application();
    #[cfg(not(any(target_family = "wasm", target_os = "ios")))]
    let app = gpui_kit::application();

    app.with_assets(gpui_kit::assets::Assets::new(""))
        .run(nervboard_ui_probe::open);
}
