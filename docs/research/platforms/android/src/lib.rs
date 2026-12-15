#[unsafe(no_mangle)]
fn android_main(app: gpui_android::AndroidApp) {
    gpui_android::init(app);
    gpui_kit::Application::with_platform(gpui_android::current_platform(false))
        .with_assets(gpui_kit::assets::Assets::new(""))
        .run(nervboard_ui_probe::open);
}
