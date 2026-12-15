use quote::ToTokens;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use syn::{
    Attribute, ImplItem, Item, UseTree,
    visit::{self, Visit},
};

fn excluded(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        if a.path().is_ident("test") {
            return true;
        }
        if !a.path().is_ident("cfg") {
            return false;
        }
        let s = a.meta.to_token_stream().to_string().replace(' ', "");
        s == "cfg(test)" || s.starts_with("cfg(all(test,")
    })
}

fn attrs(i: &Item) -> &[Attribute] {
    match i {
        Item::Const(x) => &x.attrs,
        Item::Enum(x) => &x.attrs,
        Item::ExternCrate(x) => &x.attrs,
        Item::Fn(x) => &x.attrs,
        Item::ForeignMod(x) => &x.attrs,
        Item::Impl(x) => &x.attrs,
        Item::Macro(x) => &x.attrs,
        Item::Mod(x) => &x.attrs,
        Item::Static(x) => &x.attrs,
        Item::Struct(x) => &x.attrs,
        Item::Trait(x) => &x.attrs,
        Item::TraitAlias(x) => &x.attrs,
        Item::Type(x) => &x.attrs,
        Item::Union(x) => &x.attrs,
        Item::Use(x) => &x.attrs,
        _ => &[],
    }
}

fn use_paths(
    tree: &UseTree,
    prefix: &mut Vec<String>,
    f: &mut impl FnMut(&[String], Option<&str>),
) {
    match tree {
        UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            use_paths(&p.tree, prefix, f);
            prefix.pop();
        }
        UseTree::Group(g) => {
            for t in &g.items {
                use_paths(t, prefix, f);
            }
        }
        UseTree::Name(n) => {
            prefix.push(n.ident.to_string());
            f(prefix, None);
            prefix.pop();
        }
        UseTree::Rename(n) => {
            prefix.push(n.ident.to_string());
            f(prefix, Some(&n.rename.to_string()));
            prefix.pop();
        }
        UseTree::Glob(_) => {
            prefix.push("*".to_owned());
            f(prefix, None);
            prefix.pop();
        }
    }
}

#[derive(Default)]
struct Audit {
    nodes: BTreeSet<String>,
    aliases: BTreeMap<String, String>,
    edges: BTreeMap<(String, String), BTreeSet<String>>,
    files: BTreeSet<PathBuf>,
    errors: Vec<String>,
    desktop_boundary: bool,
}

struct Scanner<'a> {
    audit: &'a mut Audit,
    scope: Vec<String>,
    file: PathBuf,
    module_dir: PathBuf,
}

impl Scanner<'_> {
    fn edge(&mut self, segments: &[String], line: usize) {
        if self.audit.desktop_boundary
            && segments.first().is_some_and(|s| s == "neuromita")
            && (segments.get(1).is_some_and(|s| s == "api")
                || (segments.get(1).is_some_and(|s| s == "settings")
                    && segments.get(2).is_some_and(|s| s == "SettingsApi" || s == "*"))
                || (segments.get(1).is_some_and(|s| s == "finetune")
                    && segments.get(2).is_some_and(|s| matches!(s.as_str(), "FineTuneStore" | "FineTuneCollector" | "*")))
                || (segments.get(1).is_some_and(|s| s == "updater")
                    && match segments.get(2).map(String::as_str) {
                        Some("check") => segments.get(3).is_none_or(|s| matches!(s.as_str(), "check_native_update" | "download_native_update" | "*")),
                        Some("install") => segments.get(3).is_none_or(|s| matches!(s.as_str(), "prepare_reviewed_native_update" | "prepare_latest_native_update" | "schedule_prepared_native_update" | "cancel_scheduled_native_update" | "*")),
                        Some("*") => true,
                        _ => false,
                    }))
        {
            self.audit.errors.push(format!(
                "desktop authority bypass at {}:{line}: {}",
                self.file.display(), segments.join("::")
            ));
        }
        let Some(from) = self.scope.first() else {
            return;
        };
        let mut path = match segments.first().map(String::as_str) {
            Some("crate" | "neuromita") => Vec::new(),
            Some("self" | "super") => self.scope.clone(),
            _ => return,
        };
        let mut i = 0;
        while i < segments.len() {
            match segments[i].as_str() {
                "crate" | "neuromita" | "self" if i == 0 => {}
                "super" => {
                    path.pop();
                }
                _ => {
                    path.extend_from_slice(&segments[i..]);
                    break;
                }
            }
            i += 1;
        }
        let Some(to) = path.first() else {
            return;
        };
        let to = self.audit.aliases.get(to).unwrap_or(to);
        if from != to && self.audit.nodes.contains(to) {
            self.audit
                .edges
                .entry((from.clone(), to.clone()))
                .or_default()
                .insert(format!("{}:{line}", self.file.display()));
        } else if to == "*" {
            self.audit.errors.push(format!(
                "root glob import at {}:{line} cannot be attributed",
                self.file.display()
            ));
        }
    }

    fn module(&mut self, m: &syn::ItemMod) {
        let name = m.ident.to_string();
        let mut scope = self.scope.clone();
        scope.push(name.clone());
        let module_dir = self.module_dir.join(&name);
        if let Some((_, items)) = &m.content {
            let mut s = Scanner {
                audit: self.audit,
                scope,
                file: self.file.clone(),
                module_dir,
            };
            for i in items {
                s.visit_item(i);
            }
        } else {
            let explicit = m.attrs.iter().find_map(|a| {
                if !a.path().is_ident("path") {
                    return None;
                }
                let syn::Meta::NameValue(n) = &a.meta else {
                    return None;
                };
                let syn::Expr::Lit(l) = &n.value else {
                    return None;
                };
                let syn::Lit::Str(v) = &l.lit else {
                    return None;
                };
                Some(v.value())
            });
            let direct = self.module_dir.join(format!("{name}.rs"));
            let path = if let Some(p) = explicit {
                self.file.parent().unwrap().join(p)
            } else if direct.is_file() {
                direct
            } else {
                module_dir.join("mod.rs")
            };
            scan_file(self.audit, scope, path, module_dir);
        }
    }
}

impl<'ast> Visit<'ast> for Scanner<'_> {
    fn visit_item(&mut self, i: &'ast Item) {
        if excluded(attrs(i)) {
            return;
        }
        if let Item::Mod(m) = i {
            self.module(m);
        } else {
            visit::visit_item(self, i);
        }
    }
    fn visit_impl_item(&mut self, i: &'ast ImplItem) {
        let a = match i {
            ImplItem::Const(x) => &x.attrs[..],
            ImplItem::Fn(x) => &x.attrs[..],
            ImplItem::Type(x) => &x.attrs[..],
            ImplItem::Macro(x) => &x.attrs[..],
            _ => &[],
        };
        if !excluded(a) {
            visit::visit_impl_item(self, i);
        }
    }
    fn visit_item_use(&mut self, i: &'ast syn::ItemUse) {
        use_paths(&i.tree, &mut Vec::new(), &mut |p, _| {
            self.edge(p, i.use_token.span.start().line)
        });
    }
    fn visit_path(&mut self, p: &'ast syn::Path) {
        let names = p
            .segments
            .iter()
            .map(|x| x.ident.to_string())
            .collect::<Vec<_>>();
        if let Some(first) = p.segments.first() {
            self.edge(&names, first.ident.span().start().line);
        }
        visit::visit_path(self, p);
    }
}

fn scan_file(audit: &mut Audit, scope: Vec<String>, file: PathBuf, module_dir: PathBuf) {
    let ast = fs::read_to_string(&file)
        .map_err(|e| e.to_string())
        .and_then(|s| syn::parse_file(&s).map_err(|e| e.to_string()));
    match ast {
        Ok(ast) => {
            audit.files.insert(file.clone());
            let mut s = Scanner {
                audit,
                scope,
                file,
                module_dir,
            };
            for i in &ast.items {
                s.visit_item(i);
            }
        }
        Err(e) => audit.errors.push(format!("{}: {e}", file.display())),
    }
}

fn main() {
    let root = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "src/lib.rs".to_owned()),
    );
    let ast = syn::parse_file(&fs::read_to_string(&root).expect("read library root"))
        .expect("parse library root");
    let mut audit = Audit {
        desktop_boundary: std::env::args().skip(2).any(|arg| arg == "--desktop-boundary"),
        ..Audit::default()
    };
    for i in &ast.items {
        if excluded(attrs(i)) {
            continue;
        }
        if let Item::Mod(m) = i {
            audit.nodes.insert(m.ident.to_string());
        }
    }
    for i in &ast.items {
        if excluded(attrs(i)) {
            continue;
        }
        if let Item::Use(u) = i {
            use_paths(&u.tree, &mut Vec::new(), &mut |p, alias| {
                let p = if p.first().is_some_and(|x| x == "crate" || x == "self") {
                    &p[1..]
                } else {
                    p
                };
                if p.len() >= 2 && audit.nodes.contains(&p[0]) {
                    audit
                        .aliases
                        .insert(alias.unwrap_or(p.last().unwrap()).to_owned(), p[0].clone());
                }
            });
        }
    }
    scan_file(
        &mut audit,
        Vec::new(),
        root.clone(),
        root.parent().unwrap_or(Path::new(".")).to_owned(),
    );
    if audit.desktop_boundary {
        for error in &audit.errors {
            eprintln!("{error}");
        }
        eprintln!("desktop boundary reachable_files={}", audit.files.len());
        if !audit.errors.is_empty() {
            std::process::exit(1);
        }
        return;
    }
    for n in &audit.nodes {
        println!("NODE\t{n}");
    }
    for ((a, b), sites) in &audit.edges {
        println!(
            "EDGE\t{a}\t{b}\t{}",
            sites.iter().cloned().collect::<Vec<_>>().join(",")
        );
    }
    for e in &audit.errors {
        eprintln!("{e}");
    }
    let mut remaining = audit.nodes.clone();
    let mut order = Vec::new();
    while !remaining.is_empty() {
        let next = remaining
            .iter()
            .find(|n| {
                !audit
                    .edges
                    .keys()
                    .any(|(a, b)| a == *n && remaining.contains(b))
            })
            .cloned();
        let Some(n) = next else {
            break;
        };
        remaining.remove(&n);
        order.push(n);
    }
    eprintln!(
        "modules={} edges={} reachable_files={}",
        audit.nodes.len(),
        audit.edges.len(),
        audit.files.len()
    );
    if !remaining.is_empty() {
        eprintln!("dependency cycle or path to cycle: {remaining:?}");
    }
    if !remaining.is_empty() || !audit.errors.is_empty() {
        std::process::exit(1);
    }
    println!("ORDER\t{}", order.join("\t"));
}
