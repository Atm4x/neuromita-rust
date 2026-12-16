//! Explicit-source dependency graph for the Rune composition root.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct RuneGraph {
    modules: BTreeSet<Vec<String>>,
    paths: BTreeMap<(Vec<String>, Vec<String>), BTreeSet<String>>,
}

fn owner(module: &[String]) -> String {
    match module {
        [] => "<root>".into(),
        [family, child, ..] if matches!(family.as_str(), "features" | "components") => format!("{family}::{child}"),
        [first, ..] => first.clone(),
    }
}

fn role(name: &str) -> &'static str {
    match name {
        "features::session" | "model_catalog" | "numeric_policy" | "theme"
        | "components::scoped_slot" | "components::scoped_combobox"
        | "components::scoped_scroll" | "components::control_visuals" => "shared",
        "<root>" | "state" | "features" => "composition",
        _ if name.starts_with("features::") => "feature",
        _ if name.starts_with('@') => "external",
        _ => "surface-or-adapter",
    }
}

fn implementation(name: &str) -> bool { matches!(role(name), "feature" | "shared") }

impl RuneGraph {
    pub(crate) fn module(&mut self, scope: &[String]) { self.modules.insert(scope.to_vec()); }

    pub(crate) fn path(&mut self, scope: &[String], segments: &[String], site: String) {
        self.paths.entry((scope.to_vec(), segments.to_vec())).or_default().insert(site);
    }

    fn target(&self, scope: &[String], path: &[String], aliases: &BTreeMap<String, String>) -> Option<String> {
        let names = path.iter().map(String::as_str).collect::<Vec<_>>();
        let explicitly_rooted = matches!(names.as_slice(), ["crate", "desktop", ..] | ["self" | "super", ..]);
        let mut absolute = match names.as_slice() {
            ["crate", "desktop", rest @ ..] => rest.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            ["crate", "desktop_common", module, ..] => return Some(format!("@desktop-common::{module}")),
            ["neuromita", module, ..] => return Some(format!("@core::{module}")),
            [first @ ("rune" | "rune_kit" | "rune_core"), ..] => return Some(format!("@{first}")),
            ["self" | "super", ..] => {
                let mut absolute = scope.to_vec();
                let mut remaining = names.as_slice();
                if let ["self", rest @ ..] = remaining { remaining = rest; }
                while let ["super", rest @ ..] = remaining { absolute.pop()?; remaining = rest; }
                absolute.extend(remaining.iter().map(|s| s.to_string()));
                absolute
            }
            // Resolve directly declared children. Imported names are represented by their
            // use-path; arbitrary expression/name resolution requires the compiler.
            [first, ..] if scope.is_empty() || self.modules.contains(&[scope, &[first.to_string()]].concat()) => [scope, path].concat(),
            _ => return None,
        };
        if let Some(first) = absolute.first_mut()
            && let Some(alias) = aliases.get(first) { *first = alias.clone(); }
        while !absolute.is_empty() && !self.modules.contains(&absolute) {
            absolute.pop();
        }
        if absolute.is_empty() && !explicitly_rooted { return None; }
        Some(owner(&absolute))
    }

    pub(crate) fn report(&self, aliases: &BTreeMap<String, String>) -> Vec<String> {
        let mut nodes: BTreeSet<_> = self.modules.iter().map(|m| owner(m)).collect();
        nodes.insert("<root>".into());
        let mut edges = BTreeMap::<(String, String), BTreeSet<String>>::new();
        for ((scope, path), sites) in &self.paths {
            let from = owner(scope);
            let Some(to) = self.target(scope, path, aliases) else { continue };
            if from == to { continue; }
            nodes.insert(to.clone());
            edges.entry((from, to)).or_default().extend(sites.iter().cloned());
        }
        for node in &nodes { println!("RUNE_NODE\t{node}\t{}", role(node)); }
        let mut errors = Vec::new();
        for ((from, to), sites) in &edges {
            println!("RUNE_EDGE\t{from}\t{to}\t{}", sites.iter().cloned().collect::<Vec<_>>().join(","));
            if implementation(from) && implementation(to) { println!("RUNE_IMPL_EDGE\t{from}\t{to}"); }
            if implementation(from) && role(to) != "external" && !implementation(to) {
                errors.push(format!("Rune implementation reverse dependency: {from} -> {to}"));
            }
        }
        let mut remaining: BTreeSet<_> = nodes.into_iter().filter(|n| implementation(n)).collect();
        let mut order = Vec::new();
        while let Some(next) = remaining.iter().find(|from| !edges.keys().any(|(a, b)| a == *from && remaining.contains(b))).cloned() {
            remaining.remove(&next);
            order.push(next);
        }
        if remaining.is_empty() { println!("RUNE_IMPL_ORDER\t{}", order.join("\t")); }
        else { errors.push(format!("Rune implementation dependency cycle or path to cycle: {remaining:?}")); }
        errors
    }
}
