use std::{path::Path, process::Command};

#[test]
fn production_core_has_no_module_cycles() {
    let output = Command::new(env!("CARGO_BIN_EXE_core-architecture-audit"))
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/lib.rs"))
        .output()
        .expect("audit the production Core");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let graph = String::from_utf8(output.stdout).unwrap();
    let order = graph
        .lines()
        .find_map(|line| line.strip_prefix("ORDER\t"))
        .expect("Core topological order");
    for module in [
        "timeline",
        "character",
        "game_context",
        "generation",
        "request",
    ] {
        assert!(
            order.split('\t').any(|name| name == module),
            "missing production module {module}"
        );
    }
}

fn dependencies(package: &str) -> std::collections::BTreeSet<String> {
    // Include dev-dependencies. A test fixture importing Core would silently
    // bring the application back into every focused build of that package.
    let output = Command::new(env!("CARGO"))
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .args([
            "tree",
            "--locked",
            "--offline",
            "--prefix",
            "none",
            "--all-features",
            // Linux CI must inspect Windows-only dependencies too.
            "--target",
            "all",
            "-p",
            package,
        ])
        .output()
        .expect("inspect workspace dependencies");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
        .collect()
}

#[test]
fn focused_crates_stay_independent_of_application_and_adapters() {
    let packages = dependencies("neuromita-*");
    for forbidden in ["neuromita", "rune", "rmcp", "reqwest", "cpal"] {
        assert!(
            !packages.contains(forbidden),
            "focused build depends on {forbidden}"
        );
    }
}

#[test]
fn timeline_knowledge_and_generation_build_independently() {
    let domains = [
        "neuromita-timeline",
        "neuromita-knowledge",
        "neuromita-generation",
    ];
    for domain in domains {
        let packages = dependencies(domain);
        assert!(packages.contains(domain), "missing package {domain}");
        for other in domains {
            if other != domain {
                assert!(!packages.contains(other), "{domain} depends on {other}");
            }
        }
    }
}
