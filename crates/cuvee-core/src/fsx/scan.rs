//! Fails on any write in production code that goes around [`super`]: each
//! file outside the tests is read, its test-only items are left out, and
//! what is left may not hold any text [`offences`] lists.

use std::path::{Path, PathBuf};

/// Text that changes the disk without fsx's check, with what to use
/// instead. Programs are matched apart, in [`commands`].
const FORBIDDEN: &[(&str, &str)] = &[
    ("std::fs", "crate::fsx::fs"),
    ("File::create", "fsx::fs::create"),
    ("File::options", "fsx::fs::open_with"),
    ("OpenOptions::", "fsx::fs::open_with"),
    ("DirBuilder::", "fsx::fs::create_dir_with"),
    ("os::unix::fs::symlink", "no links: none are made"),
    ("os::unix::fs::chown", "no owner changes"),
    ("os::unix::fs::lchown", "no owner changes"),
    ("os::unix::fs::fchown", "no owner changes"),
    ("os::unix::fs::chroot", "no root changes"),
    ("xattr::set", "no attribute is written"),
    ("xattr::remove", "no attribute is removed"),
    ("to_file_", "write the bytes through fsx::fs::write"),
    (".persist(", "fsx::fs::rename"),
    ("persist_noclobber", "fsx::fs::rename"),
];

/// rustix's file functions that only read.
const RUSTIX_READS: &[&str] = &["stat", "lstat", "fstat", "statvfs", "access", "Access"];

/// Programs started with `Command::new` that change no file: `ps` and
/// `lsof` list processes, and `defaults` is only ever asked to read.
/// Every other program starts through `fsx::command`, which checks the
/// path it changes, or `fsx::command_ending_processes`.
const READ_ONLY_PROGRAMS: &[&str] = &["PS", "LSOF", "defaults"];

/// Each way `code` writes around fsx, as a sentence.
fn offences(code: &str) -> Vec<String> {
    let mut found: Vec<String> = FORBIDDEN
        .iter()
        .filter(|(text, _)| code.contains(text))
        .map(|(text, instead)| format!("{text}: use {instead}"))
        .collect();
    found.extend(
        after(code, "rustix::fs::")
            .filter(|&name| !RUSTIX_READS.contains(&name))
            .map(|name| format!("rustix::fs::{name}: use crate::fsx::fs")),
    );
    found.extend(commands(code));
    found
}

/// Each program `code` starts with `Command::new` that is not known to
/// change no file, as written between the parentheses.
fn commands(code: &str) -> impl Iterator<Item = String> + '_ {
    const NEW: &str = "Command::new(";
    code.match_indices(NEW)
        .map(|(at, _)| {
            let rest = &code[at + NEW.len()..];
            rest[..rest.find(')').unwrap_or(rest.len())].trim()
        })
        .filter(|program| !READ_ONLY_PROGRAMS.contains(program))
        .map(|program| format!("Command::new({program}): use fsx::command"))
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
    for code in [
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
    ] {
        assert_eq!(offences(code).len(), 1, "{code}");
    }
}

#[test]
fn reading_and_read_only_programs_are_not_writes() {
    for code in [
        "fs::read(path)",
        "rustix::fs::stat(path)",
        "rustix::fs::statvfs(path)",
        "rustix::fs::access(path, rustix::fs::Access::WRITE_OK)",
        "xattr::get(path, name)",
        "Command::new(PS)",
        "Command::new(LSOF)",
        "Command::new(defaults)",
        "use std::os::unix::fs::PermissionsExt;",
        "use std::os::unix::fs::DirBuilderExt;",
    ] {
        assert_eq!(offences(code), Vec::<String>::new(), "{code}");
    }
}

#[test]
fn test_items_are_left_out_and_the_rest_kept() {
    let code = "fn a() {}\n#[cfg(test)]\nmod tests;\n#[cfg(test)]\n#[allow(x)]\nfn b() {\n    std::fs::write(p, d);\n}\n#[cfg(any(test, feature = \"test-support\"))]\nmod testing {\n    fn c() {\n        std::fs::write(p, d);\n    }\n}\nfn d() {}\n";
    assert_eq!(without_tests(code), "fn a() {}\nfn d() {}\n");
}
