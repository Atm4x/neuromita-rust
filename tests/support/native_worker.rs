use std::{fs, path::Path, process::Command, sync::OnceLock};

/// Compile the protocol fixture once per test binary. Each test still gets
/// a private executable it can replace, modify or delete without affecting
/// other tests. No files are shared across runs or different toolchains.
pub fn install(path: &Path) {
    static IMAGE: OnceLock<(Vec<u8>, fs::Permissions)> = OnceLock::new();
    let mut built_here = false;
    let (bytes, permissions) = IMAGE.get_or_init(|| {
        let source =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native_protocol_worker.rs");
        let output = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .arg("--edition=2021")
            .arg(source)
            .arg("-o")
            .arg(path)
            .output()
            .expect("compile native protocol fixture");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        built_here = true;
        (
            fs::read(path).unwrap(),
            fs::metadata(path).unwrap().permissions(),
        )
    });
    if !built_here {
        fs::write(path, bytes).unwrap();
        fs::set_permissions(path, permissions.clone()).unwrap();
    }
}
