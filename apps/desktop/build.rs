use std::{env, fs, path::PathBuf};

fn main() {
    let path = "../../packaging/macos/identities.json";
    println!("cargo:rerun-if-changed={path}");
    let identities: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(path).expect("identity manifest")).unwrap();
    for field in ["app_name", "bundle_id", "keychain_service"] {
        assert_ne!(
            identities["test"][field], identities["product"][field],
            "test identity must be distinct: {field}"
        );
    }
    let isolated = env::var_os("CARGO_FEATURE_ISOLATED_TEST_IDENTITY").is_some();
    if isolated && env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // The Rust password helpers cannot pass a noninteractive LAContext to SecItemAdd.
        let source = "src/bot_profile/vault/keychain.m";
        println!("cargo:rerun-if-changed={source}");
        let object = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("test-keychain.o");
        let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
            Ok("aarch64") => "arm64",
            Ok("x86_64") => "x86_64",
            _ => panic!("Unsupported macOS test architecture"),
        };
        let status = std::process::Command::new("xcrun")
            .args([
                "--sdk",
                "macosx",
                "clang",
                "-arch",
                arch,
                "-mmacosx-version-min=11.0",
                "-fobjc-arc",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-c",
                source,
                "-o",
            ])
            .arg(&object)
            .status()
            .expect("compile test Keychain adapter");
        assert!(status.success(), "test Keychain adapter failed to compile");
        println!("cargo:rustc-link-arg={}", object.display());
        println!("cargo:rustc-link-lib=framework=LocalAuthentication");
        println!("cargo:rustc-link-lib=framework=Security");
        println!("cargo:rustc-link-lib=framework=Foundation");
    }
    let selected = &identities[if isolated { "test" } else { "product" }];
    let mut code = format!("pub const ISOLATED: bool = {isolated};\n");
    for (key, constant) in [
        ("app_name", "APP_NAME"),
        ("bundle_id", "BUNDLE_ID"),
        ("keychain_service", "KEYCHAIN_SERVICE"),
    ] {
        code.push_str(&format!(
            "pub const {constant}: &str = {:?};\n",
            selected[key].as_str().expect("identity field")
        ));
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("identity.rs"),
        code,
    )
    .unwrap();
}
