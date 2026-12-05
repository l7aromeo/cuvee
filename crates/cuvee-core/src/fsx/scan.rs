//! Fails on any write or program in production code that goes around
//! [`super`]: each file outside the tests is read, its test-only items are
//! left out, and what is left may not hold any text [`offences`] lists.
//! Each `use` declaration is read path by path, so no grouped, renamed or
//! `*` import hides a name the text check looks for.

use std::path::{Path, PathBuf};

/// Text that changes the disk, or starts a program, without fsx's check,
/// with what to use instead.
const FORBIDDEN: &[(&str, &str)] = &[
    ("std::fs", "crate::fsx::fs"),
    ("File::create", "fsx::fs::create"),
    ("File::options", "fsx::fs::open_with"),
    ("OpenOptions::", "fsx::fs::open_with"),
    ("DirBuilder::", "fsx::fs::create_dir_with"),
    (".set_permissions(", "fsx::fs::set_permissions"),
    (".set_times(", "fsx::fs::set_modified"),
    (".set_modified(", "fsx::fs::set_modified"),
    ("unix::fs::symlink", "no links: none are made"),
    ("unix::fs::chown", "no owner changes"),
    ("unix::fs::lchown", "no owner changes"),
    ("unix::fs::fchown", "no owner changes"),
    ("unix::fs::chroot", "no root changes"),
    ("unix::net", "no sockets: binding one makes a file"),
    ("xattr::set", "no attribute is written"),
    ("xattr::remove", "no attribute is removed"),
    ("to_file_", "write the bytes through fsx::fs::write"),
    (".persist(", "fsx::fs::rename"),
    ("persist_noclobber", "fsx::fs::rename"),
    ("Command::new", "a program fsx starts"),
    ("process::Command", "the Command fsx gives"),
    ("extern crate", "a crate Cargo.toml names, by its name"),
];

/// rustix's file functions that only read.
const RUSTIX_READS: &[&str] = &["stat", "lstat", "fstat", "statvfs", "access", "Access"];

/// Modules whose items change the disk or start programs. One imported
/// under another name or by `*`, or a module above one renamed, would hide
/// what [`FORBIDDEN`] looks for.
const GUARDED: &[&str] = &[
    "std::fs",
    "std::process",
    "std::os::unix::fs",
    "rustix",
    "xattr",
];

/// A path a `use` declaration brings in, and the name it is given.
struct Import {
    path: String,
    rename: Option<String>,
}

/// Each way `code` writes around fsx, as a sentence: each `use`
/// declaration is read path by path, and the rest as text.
fn offences(code: &str) -> Vec<String> {
    let (trees, rest) = uses(code);
    let mut found = in_text(&rest);
    for tree in trees {
        let mut imports = Vec::new();
        expand("", &tree, &mut imports);
        found.extend(imports.iter().filter_map(offence));
    }
    found
}

/// The ways `text` writes around fsx.
fn in_text(text: &str) -> Vec<String> {
    let mut found: Vec<String> = FORBIDDEN
        .iter()
        .filter(|(forbidden, _)| text.contains(forbidden))
        .map(|(forbidden, instead)| format!("{forbidden}: use {instead}"))
        .collect();
    found.extend(
        after(text, "rustix::fs::")
            .filter(|&name| !RUSTIX_READS.contains(&name))
            .map(|name| format!("rustix::fs::{name}: use crate::fsx::fs")),
    );
    found
}

/// What is wrong with `import`, if anything: the first of its path's
/// offences, else a guarded module's items renamed or taken by `*`.
fn offence(import: &Import) -> Option<String> {
    let path = import.path.trim_start_matches("::");
    if let Some(found) = in_text(path).into_iter().next() {
        return Some(found);
    }
    let (module, glob) = match path.strip_suffix("::*") {
        Some(module) => (module, true),
        None => (path, false),
    };
    let guarded = GUARDED.iter().any(|guarded| {
        module == *guarded
            || module.starts_with(&format!("{guarded}::"))
            || guarded.starts_with(&format!("{module}::"))
    });
    match (&import.rename, glob) {
        (Some(name), _) if guarded => Some(format!("{path} as {name}: name it as it is")),
        (None, true) if guarded => Some(format!("{path}: name each item")),
        _ => None,
    }
}

/// The trees of `code`'s `use` declarations, each on one line, and the
/// rest of `code`. A declaration starts a line, as rustfmt writes it.
fn uses(code: &str) -> (Vec<String>, String) {
    let mut trees = Vec::new();
    let mut rest = String::new();
    let mut lines = code.lines();
    while let Some(line) = lines.next() {
        let Some(tree) = declared(line.trim_start()) else {
            rest.push_str(line);
            rest.push('\n');
            continue;
        };
        let mut tree = tree.to_owned();
        while !tree.contains(';') {
            let Some(next) = lines.next() else { break };
            tree.push(' ');
            tree.push_str(next.trim());
        }
        let end = tree.find(';').unwrap_or(tree.len());
        trees.push(tree[..end].split_whitespace().collect::<Vec<_>>().join(" "));
    }
    (trees, rest)
}

/// The tree of the `use` declaration `line` starts, if it starts one.
fn declared(line: &str) -> Option<&str> {
    let line = match line.strip_prefix("pub") {
        Some(rest) if rest.starts_with('(') => rest.split_once(')')?.1.trim_start(),
        Some(rest) => rest.trim_start(),
        None => line,
    };
    line.strip_prefix("use ")
}

/// Each path `tree` imports below `prefix`, into `imports`.
fn expand(prefix: &str, tree: &str, imports: &mut Vec<Import>) {
    let tree = tree.trim();
    if let Some(open) = tree.find('{') {
        let head = format!("{prefix}{}", tree[..open].trim());
        let close = tree.rfind('}').unwrap_or(tree.len());
        for part in top_level(&tree[open + 1..close]) {
            expand(&head, part, imports);
        }
        return;
    }
    if tree.is_empty() {
        return;
    }
    let (path, rename) = match tree.split_once(" as ") {
        Some((path, name)) => (path.trim(), Some(name.trim().to_owned())),
        None => (tree, None),
    };
    let path = if path == "self" {
        prefix.trim_end_matches("::").to_owned()
    } else {
        format!("{prefix}{path}")
    };
    imports.push(Import { path, rename });
}

/// `list` cut at each comma outside braces.
fn top_level(list: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0usize, 0);
    for (at, c) in list.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&list[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&list[start..]);
    parts
}

/// The name that follows each `prefix` in `code`.
fn after<'a>(code: &'a str, prefix: &'a str) -> impl Iterator<Item = &'a str> + 'a {
    code.match_indices(prefix).map(move |(at, _)| {
        let rest = &code[at + prefix.len()..];
        let end = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        &rest[..end]
    })
}

/// `code` without the items marked for tests alone: each item after
/// `#[cfg(test)]` or `#[cfg(any(test, …))]`, to its `;` or its closing
/// brace.
fn without_tests(code: &str) -> String {
    let mut kept = String::new();
    let mut lines = code.lines();
    while let Some(line) = lines.next() {
        let attribute = line.trim();
        if attribute.starts_with("#[cfg(test)]") || attribute.starts_with("#[cfg(any(test") {
            let mut depth = 0i32;
            let mut opened = false;
            for line in lines.by_ref() {
                let item = line.trim();
                if !opened && item.starts_with("#[") {
                    continue;
                }
                for c in line.chars() {
                    match c {
                        '{' => {
                            depth += 1;
                            opened = true;
                        }
                        '}' => depth -= 1,
                        _ => {}
                    }
                }
                if (opened && depth <= 0) || (!opened && item.ends_with(';')) {
                    break;
                }
            }
        } else if !attribute.starts_with("//") {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    kept
}

/// Whether `path`, under `src`, holds production code: not a test or
/// test-support file, and not fsx itself or this scan.
fn production(src: &Path, path: &Path) -> bool {
    let relative = path.strip_prefix(src).unwrap_or(path);
    let name = relative.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let test_folder = relative
        .components()
        .any(|c| matches!(c.as_os_str().to_str(), Some("tests" | "testing")));
    path.extension().is_some_and(|e| e == "rs")
        && !test_folder
        && !matches!(name, "tests.rs" | "testing.rs" | "real.rs")
        && relative != Path::new("fsx.rs")
        && relative != Path::new("fsx/scan.rs")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn production_code_writes_only_through_fsx() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    files.sort();
    let mut seen = 0;
    let mut offending = Vec::new();
    for path in files.iter().filter(|p| production(&src, p)) {
        seen += 1;
        let code = without_tests(&std::fs::read_to_string(path).unwrap());
        for offence in offences(&code) {
            offending.push(format!(
                "{}: {offence}",
                path.strip_prefix(&src).unwrap().display()
            ));
        }
    }
    assert!(seen > 40, "only {seen} production files were read");
    assert!(
        offending.is_empty(),
        "writes around fsx:\n{}",
        offending.join("\n")
    );
}

#[test]
fn each_way_to_write_around_fsx_is_found() {
    let missed = [
        "use std::fs;",
        "std::fs::write(path, b\"\")",
        "File::create(path)",
        "File::options().write(true)",
        "OpenOptions::new().append(true)",
        "DirBuilder::new().create(dir)",
        "std::os::unix::fs::symlink(a, b)",
        "std::os::unix::fs::chown(a, None, None)",
        "std::os::unix::fs::lchown(a, None, None)",
        "std::os::unix::fs::fchown(f, None, None)",
        "std::os::unix::fs::chroot(a)",
        "xattr::set(path, name, value)",
        "xattr::remove(path, name)",
        "info.to_file_xml(path)",
        "temp.persist(path)",
        "temp.persist_noclobber(path)",
        "rustix::fs::unlink(path)",
        "Command::new(CODESIGN)",
        "Command::new(\"/usr/bin/tar\")",
        // A name the allow-list once took, holding another program.
        "const PS: &str = \"/bin/rm\";\nCommand::new(PS).arg(p)",
        "Command::new(defaults)",
        "fn program() -> std::process::Command",
        "use std::{fs, io};\nfs::write(p, d)",
        "use std::{\n    io,\n    process::{Command, Output},\n};",
        "use std::os::unix::fs::{self as ufs};\nufs::symlink(a, b)",
        "use std::os::unix;\nunix::fs::symlink(a, b)",
        "use std::process::Command as Program;\nProgram::new(\"/bin/rm\")",
        "use std as s;\ns::fs::write(p, d)",
        "use rustix::fs::{unlink};\nunlink(p)",
        "use xattr as x;\nx::set(p, n, v)",
        "use std::os::unix::fs::*;\nsymlink(a, b)",
        "File::open(p)?.set_permissions(perm)",
        "File::open(p)?.set_times(times)",
        "File::open(p)?.set_modified(now)",
        "extern crate std as s;",
        "use std::os::unix::net::UnixListener;\nUnixListener::bind(p)",
        "std::os::unix::net::UnixDatagram::bind(p)",
        "use std::os::unix::net::{UnixDatagram as D};\nD::bind(p)",
    ]
    .into_iter()
    .map(|code| (code, offences(code)))
    .filter(|(_, found)| found.len() != 1)
    .map(|(code, found)| format!("{code:?} -> {found:?}"))
    .collect::<Vec<_>>();
    assert!(missed.is_empty(), "not found once:\n{}", missed.join("\n"));
}

#[test]
fn reading_and_read_only_programs_are_not_writes() {
    let taken = [
        "fs::read(path)",
        "rustix::fs::stat(path)",
        "rustix::fs::statvfs(path)",
        "rustix::fs::access(path, rustix::fs::Access::WRITE_OK)",
        "xattr::get(path, name)",
        "crate::fsx::command_listing_processes(PS)",
        "crate::fsx::command_reading(defaults)",
        "use std::os::unix::fs::PermissionsExt;",
        "use std::os::unix::fs::DirBuilderExt;",
        "use std::process::{ExitStatus, Output};",
        "use std::io::{self, Write};",
        "use std::{\n    io,\n    path::{Path, PathBuf},\n};",
        "use crate::fsx::fs as disk;",
        "use std::io::Result as IoResult;",
        "fs::set_permissions(path, perm)",
        "fs::set_modified(path, now)",
    ]
    .into_iter()
    .map(|code| (code, offences(code)))
    .filter(|(_, found)| !found.is_empty())
    .map(|(code, found)| format!("{code:?} -> {found:?}"))
    .collect::<Vec<_>>();
    assert!(taken.is_empty(), "taken for writes:\n{}", taken.join("\n"));
}

#[test]
fn test_items_are_left_out_and_the_rest_kept() {
    let code = "fn a() {}\n#[cfg(test)]\nmod tests;\n#[cfg(test)]\n#[allow(x)]\nfn b() {\n    std::fs::write(p, d);\n}\n#[cfg(any(test, feature = \"test-support\"))]\nmod testing {\n    fn c() {\n        std::fs::write(p, d);\n    }\n}\nfn d() {}\n";
    assert_eq!(without_tests(code), "fn a() {}\nfn d() {}\n");
}
