use std::{path::Path, process::Command};

fn audit(fixture: &str) -> std::process::Output {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(fixture)
        .join("lib.rs");
    Command::new(env!("CARGO_BIN_EXE_core-architecture-audit"))
        .arg(root)
        .output()
        .expect("run architecture audit")
}

#[test]
fn resolves_relative_paths_and_root_reexports() {
    let output = audit("acyclic");
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("EDGE\ta\tb\t"));
    assert!(!stdout.contains("EDGE\tb\ta\t"));
    assert!(stdout.contains("ORDER\tb\ta"));
}

#[test]
fn rejects_a_relative_dependency_cycle() {
    let output = audit("cycle");
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("EDGE\ta\tb\t"));
    assert!(stdout.contains("EDGE\tb\ta\t"));
    assert!(!stdout.contains("ORDER\t"));
}

#[test]
fn desktop_execution_dependencies_are_acyclic_and_contracts_are_a_leaf() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../src/bin/desktop-common/mod.rs");
    let output = Command::new(env!("CARGO_BIN_EXE_core-architecture-audit"))
        .arg(root)
        .output()
        .expect("run desktop architecture audit");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let graph = String::from_utf8(output.stdout).unwrap();
    assert!(graph.lines().any(|line| line == "NODE\tcontracts"));
    assert!(!graph.lines().any(|line| line.starts_with("EDGE\tcontracts\t")), "desktop contracts depend on an execution module");
    assert!(!graph.lines().any(|line| line.split('\t').nth(2) == Some("runtime") && line.starts_with("EDGE\t")), "desktop execution module depends on its composition root");
}

#[test]
fn active_desktop_and_rune_do_not_bypass_the_instance_presenter() {
    for name in ["desktop-common", "neuromita-rune"] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../src/bin").join(name).join("mod.rs");
        let output = Command::new(env!("CARGO_BIN_EXE_core-architecture-audit"))
            .arg(root).arg("--desktop-boundary").output().expect("run desktop boundary audit");
        assert!(output.status.success(), "{}: {}", name, String::from_utf8_lossy(&output.stderr));
    }
}

#[test]
fn desktop_boundary_rejects_global_calls_but_not_test_fixtures() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (name, success) in [("desktop-boundary-ok", true), ("desktop-boundary-bypass", false)] {
        let output = Command::new(env!("CARGO_BIN_EXE_core-architecture-audit"))
            .arg(fixtures.join(name).join("lib.rs")).arg("--desktop-boundary")
            .output().expect("run boundary fixture");
        assert_eq!(output.status.success(), success, "{}", String::from_utf8_lossy(&output.stderr));
        if !success {
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(stderr.contains("neuromita::api::MemoryTransferApi"));
            assert!(stderr.contains("neuromita::settings::SettingsApi"));
            assert!(stderr.contains("neuromita::finetune::FineTuneStore"));
            assert!(stderr.contains("neuromita::finetune::FineTuneCollector"));
            assert!(stderr.contains("neuromita::updater::check::download_native_update"));
            assert!(stderr.contains("neuromita::updater::install::prepare_reviewed_native_update"));
        }
    }
}
