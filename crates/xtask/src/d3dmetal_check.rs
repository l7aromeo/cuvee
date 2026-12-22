//! `xtask d3dmetal-check`: reads a build of Apple's D3DMetal and says, slice
//! by slice, whether it still offers and uses the names cuvee-d3dmetal.dylib
//! relies on; given an earlier build too, it lists the related names that
//! came or went, so a new key or call is seen before a game meets it. It only
//! reads Apple's file.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use object::read::macho::{FatArch, MachOFatFile32, MachOFatFile64};
use object::{Architecture, FileKind, Object, ObjectSection};

/// D3DMetal's framework folder, and the binary in it.
const FRAMEWORK: &str = "D3DMetal.framework";
const BINARY: &str = "D3DMetal";
/// How many folders down a folder is searched for [`FRAMEWORK`]: a GPTK
/// image keeps it at `redist/lib/external/`, a CrossOver a few deeper.
const SEARCH_DEPTH: usize = 8;

/// The slices D3DMetal must have: Intel bottles run it under Rosetta, Arm
/// bottles natively.
const ARCHES: [&str; 2] = ["x86_64", "arm64"];

/// Functions the library finds in D3DMetal by name, as Mach-O spells them.
const EXPORTS: [&str; 12] = [
    "_D3D12CreateDevice",
    "_nvapi_QueryInterface",
    "_NVSDK_NGX_D3D12_GetCapabilityParameters",
    "_NVSDK_NGX_D3D12_CreateFeature",
    "_NVSDK_NGX_D3D12_EvaluateFeature",
    "_NVSDK_NGX_D3D12_ReleaseFeature",
    "_NVSDK_NGX_D3D12_Shutdown",
    "_NVSDK_NGX_D3D12_Shutdown1",
    "__ZN19NVSDK_NGX_Parameter3SetEPKci",
    "__ZNK19NVSDK_NGX_Parameter3GetEPKcPj",
    "__ZNK19NVSDK_NGX_Parameter3GetEPKcPi",
    "__ZNK19NVSDK_NGX_Parameter3GetEPKcPf",
];
/// The class D3DMetal makes its frame interpolator through, which the
/// library's hook replaces methods of, and the framework it must come from.
const INTERPOLATOR_CLASS: &str = "_OBJC_CLASS_$_MTLFXFrameInterpolatorDescriptor";
const METALFX: &str = "/MetalFX.framework/";
/// The methods that hook replaces: D3DMetal must still send them.
const SELECTORS: [&str; 2] = [
    "newFrameInterpolatorWithDevice:compiler:",
    "encodeToCommandBuffer:",
];
/// Strings D3DMetal must hold: the NGX key the library sets on a reset, the
/// ones it hands on to MetalFX for the library to tell frames apart by, and
/// the file D3DMetal turns DLSS frame generation on by finding.
const STRINGS: [&str; 4] = [
    "DLSSG.Reset",
    "DLSSG.JitterOffsetX",
    "DLSSG.JitterOffsetY",
    "nvngx_dlssg.dll",
];
/// NGX keys the library answers in D3DMetal's place. A build holding one
/// may read it itself, and the library's answer then needs a second look.
const ANSWERED: [&str; 3] = [
    "DLSSG.MultiFrameCount",
    "DLSSG.MultiFrameCountMax",
    "DLSSG.MultiFrameIndex",
];
/// Parts of a name that make it worth listing when it comes or goes
/// between two builds: NGX, NVAPI and the frame interpolator.
const WATCHED: [&str; 8] = [
    "NVSDK_NGX_",
    "nvapi",
    "NvAPI",
    "DLSSG.",
    "nvngx",
    "FrameInterpolator",
    "MTLFX",
    "MTL4FX",
];

/// The names one slice offers and uses.
#[derive(Debug, Default)]
struct Names {
    exports: BTreeSet<String>,
    /// Each imported symbol with the library it is bound to, empty when
    /// the file names none.
    imports: BTreeMap<String, String>,
    /// The Objective-C method names it sends or defines.
    selectors: BTreeSet<String>,
    /// Its C strings.
    strings: BTreeSet<String>,
}

impl Names {
    /// Every name of the kinds the diff compares, by kind.
    fn kinds(&self) -> [(&'static str, BTreeSet<&str>); 4] {
        [
            ("export", self.exports.iter().map(String::as_str).collect()),
            ("import", self.imports.keys().map(String::as_str).collect()),
            (
                "selector",
                self.selectors.iter().map(String::as_str).collect(),
            ),
            ("string", self.strings.iter().map(String::as_str).collect()),
        ]
    }
}

/// Checks the D3DMetal at `new` and, with `old`, lists what changed since.
/// The report is the error when something the library relies on is
/// missing or changed.
pub(crate) fn check(new: &Path, old: Option<&Path>) -> Result<String, String> {
    let new_path = binary(new)?;
    let new = slices(&read(&new_path)?).map_err(|e| format!("{}: {e}", new_path.display()))?;
    let mut lines = Vec::new();
    let mut failures = 0;
    for arch in ARCHES {
        let Some(names) = new.get(arch) else {
            lines.push(line(
                "missing",
                arch,
                "slice",
                "",
                "the file has no such slice",
            ));
            failures += 1;
            continue;
        };
        for (verdict, kind, name, detail) in expectations(names) {
            failures += usize::from(verdict == "missing" || verdict == "changed");
            lines.push(line(verdict, arch, kind, name, &detail));
        }
    }
    if let Some(old) = old {
        let old_path = binary(old)?;
        let old = slices(&read(&old_path)?).map_err(|e| format!("{}: {e}", old_path.display()))?;
        lines.extend(differences(&old, &new));
    }
    let verdict = if failures == 0 {
        format!(
            "{}: every name cuvee-d3dmetal.dylib relies on is there",
            new_path.display()
        )
    } else {
        let (count, verb) = match failures {
            1 => ("1 name".to_owned(), "is"),
            n => (format!("{n} names"), "are"),
        };
        format!(
            "{}: {count} cuvee-d3dmetal.dylib relies on {verb} missing or changed",
            new_path.display()
        )
    };
    lines.push(verdict);
    let report = lines.join("\n");
    if failures == 0 {
        Ok(report)
    } else {
        Err(report)
    }
}

/// One line of the report, in columns.
fn line(verdict: &str, arch: &str, kind: &str, name: &str, detail: &str) -> String {
    let detail = if detail.is_empty() {
        String::new()
    } else {
        format!(": {detail}")
    };
    format!("{verdict:<8} {arch:<7} {kind:<9}{name}{detail}")
        .trim_end()
        .to_owned()
}

/// Each expectation on one slice: its verdict (`ok`, `missing`, `changed`
/// or `notice`), the kind of name, the name and why, when it is not `ok`.
fn expectations(names: &Names) -> Vec<(&'static str, &'static str, &'static str, String)> {
    let mut out = Vec::new();
    let present = |found: bool| if found { "ok" } else { "missing" };
    for name in EXPORTS {
        out.push((
            present(names.exports.contains(name)),
            "export",
            name,
            String::new(),
        ));
    }
    out.push(match names.imports.get(INTERPOLATOR_CLASS) {
        None => ("missing", "import", INTERPOLATOR_CLASS, String::new()),
        Some(library) if library.contains(METALFX) => {
            ("ok", "import", INTERPOLATOR_CLASS, String::new())
        }
        Some(library) => (
            "changed",
            "import",
            INTERPOLATOR_CLASS,
            format!("now from {}, not MetalFX", shown(library)),
        ),
    });
    for name in SELECTORS {
        out.push((
            present(names.selectors.contains(name)),
            "selector",
            name,
            String::new(),
        ));
    }
    for name in STRINGS {
        out.push((
            present(names.strings.contains(name)),
            "string",
            name,
            String::new(),
        ));
    }
    for name in ANSWERED {
        if names.strings.contains(name) {
            out.push((
                "notice",
                "string",
                name,
                "D3DMetal now holds a key the library answers in its place".to_owned(),
            ));
        }
    }
    out
}

/// A library's name as the report shows it.
fn shown(library: &str) -> &str {
    if library.is_empty() {
        "no named library"
    } else {
        library
    }
}

/// The watched names added or removed between `old` and `new`, slice by
/// slice, for each slice both have.
fn differences(old: &BTreeMap<&str, Names>, new: &BTreeMap<&str, Names>) -> Vec<String> {
    let mut out = Vec::new();
    let watched = |name: &str| WATCHED.iter().any(|part| name.contains(part));
    for arch in ARCHES {
        let (Some(before), Some(after)) = (old.get(arch), new.get(arch)) else {
            if old.contains_key(arch) != new.contains_key(arch) {
                out.push(line(
                    "notice",
                    arch,
                    "slice",
                    "",
                    "only one of the builds has it",
                ));
            }
            continue;
        };
        for ((kind, before), (_, after)) in before.kinds().into_iter().zip(after.kinds()) {
            for name in after.difference(&before).filter(|name| watched(name)) {
                out.push(line("added", arch, kind, name, ""));
            }
            for name in before.difference(&after).filter(|name| watched(name)) {
                out.push(line("removed", arch, kind, name, ""));
            }
        }
    }
    out
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{} could not be read: {e}", path.display()))
}

/// The D3DMetal binary `path` names: the file itself, the binary in a
/// `D3DMetal.framework`, or the binary of the one such framework in a
/// folder, such as a mounted GPTK image. A folder with several is refused,
/// naming them, rather than one picked.
fn binary(path: &Path) -> Result<PathBuf, String> {
    if path.is_file() {
        return Ok(path.to_owned());
    }
    if !path.is_dir() {
        return Err(format!("{} is neither a file nor a folder", path.display()));
    }
    let framework = if path.file_name().is_some_and(|name| name == FRAMEWORK) {
        path.to_owned()
    } else {
        let mut found = Vec::new();
        frameworks(path, SEARCH_DEPTH, &mut found)?;
        match found.as_slice() {
            [one] => one.clone(),
            [] => return Err(format!("{} holds no {FRAMEWORK}", path.display())),
            several => {
                let list: Vec<String> = several
                    .iter()
                    .map(|p| format!("  {}", p.display()))
                    .collect();
                return Err(format!(
                    "{} holds several {FRAMEWORK}; name one:\n{}",
                    path.display(),
                    list.join("\n")
                ));
            }
        }
    };
    let binary = framework.join(BINARY);
    if binary.is_file() {
        Ok(binary)
    } else {
        Err(format!("{} has no {BINARY}", framework.display()))
    }
}

/// Every [`FRAMEWORK`] folder in `folder`, at most `depth` folders down,
/// not following links, so a framework is found once.
fn frameworks(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries =
        fs::read_dir(folder).map_err(|e| format!("{} could not be read: {e}", folder.display()))?;
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let path = entry.path();
        if entry.file_name() == FRAMEWORK {
            found.push(path);
        } else if depth > 1 {
            frameworks(&path, depth - 1, found)?;
        }
    }
    Ok(())
}

/// The names of each x86_64 and arm64 slice of `data`, a thin or universal
/// 64-bit Mach-O file, by the slice's processor.
fn slices(data: &[u8]) -> Result<BTreeMap<&'static str, Names>, String> {
    let kind = FileKind::parse(data).map_err(|e| e.to_string())?;
    let thin: Vec<&[u8]> = match kind {
        FileKind::MachO64 => vec![data],
        FileKind::MachOFat32 => MachOFatFile32::parse(data)
            .map_err(|e| e.to_string())?
            .arches()
            .iter()
            .map(|arch| arch.data(data).map_err(|e| e.to_string()))
            .collect::<Result<_, _>>()?,
        FileKind::MachOFat64 => MachOFatFile64::parse(data)
            .map_err(|e| e.to_string())?
            .arches()
            .iter()
            .map(|arch| arch.data(data).map_err(|e| e.to_string()))
            .collect::<Result<_, _>>()?,
        _ => return Err("not a 64-bit Mach-O file".into()),
    };
    let mut out = BTreeMap::new();
    for data in thin {
        let file = object::File::parse(data).map_err(|e| e.to_string())?;
        let arch = match file.architecture() {
            Architecture::X86_64 => "x86_64",
            Architecture::Aarch64 => "arm64",
            _ => continue,
        };
        out.insert(arch, names(&file)?);
    }
    Ok(out)
}

/// The names one thin file offers and uses.
fn names(file: &object::File) -> Result<Names, String> {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let mut names = Names::default();
    for export in file.exports().map_err(|e| e.to_string())? {
        let export = export.map_err(|e| e.to_string())?;
        if let Some(name) = export.name().name() {
            names.exports.insert(text(name));
        }
    }
    for import in file.imports().map_err(|e| e.to_string())? {
        let import = import.map_err(|e| e.to_string())?;
        if let Some(name) = import.name().name() {
            names.imports.insert(text(name), text(import.library()));
        }
    }
    for section in file.sections() {
        let place = (
            section.segment_name().ok().flatten(),
            section.name().unwrap_or_default(),
        );
        let into = match place {
            (Some("__TEXT"), "__cstring") => &mut names.strings,
            (Some("__TEXT"), "__objc_methname") => &mut names.selectors,
            _ => continue,
        };
        let bytes = section.data().map_err(|e| e.to_string())?;
        into.extend(bytes.split(|&b| b == 0).filter(|s| !s.is_empty()).map(text));
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cuvee_core::testing::tempdir;

    /// Mach-O values the fixtures are built from.
    const MH_MAGIC_64: u32 = 0xFEED_FACF;
    const FAT_MAGIC: u32 = 0xCAFE_BABE;
    const FAT_MAGIC_64: u32 = 0xCAFE_BABF;
    const MH_DYLIB: u32 = 6;
    /// MH_NOUNDEFS, MH_DYLDLINK and MH_TWOLEVEL: imports name their library.
    const FLAGS: u32 = 0x85;
    const LC_SEGMENT_64: u32 = 0x19;
    const LC_SYMTAB: u32 = 0x2;
    const LC_LOAD_DYLIB: u32 = 0xC;
    const LC_DYLD_EXPORTS_TRIE: u32 = 0x8000_0033;
    const CPU_X86_64: (u32, u32) = (0x0100_0007, 3);
    const CPU_ARM64: (u32, u32) = (0x0100_000C, 0);
    /// `n_type` of an undefined external symbol: another library's.
    const N_EXT: u8 = 0x1;
    const METALFX_PATH: &str = "/System/Library/Frameworks/MetalFX.framework/Versions/A/MetalFX";

    /// What a made-up slice holds.
    #[derive(Clone)]
    struct Spec {
        exports: Vec<String>,
        /// Each import with the library it comes from.
        imports: Vec<(String, String)>,
        selectors: Vec<String>,
        strings: Vec<String>,
    }

    impl Spec {
        /// A slice with every name the library relies on.
        fn complete() -> Spec {
            let owned = |names: &[&str]| names.iter().map(|&n| n.to_owned()).collect();
            Spec {
                exports: owned(&EXPORTS),
                imports: vec![(INTERPOLATOR_CLASS.into(), METALFX_PATH.into())],
                selectors: owned(&SELECTORS),
                strings: owned(&STRINGS),
            }
        }

        fn without(mut self, name: &str) -> Spec {
            self.exports.retain(|n| n != name);
            self.imports.retain(|(n, _)| n != name);
            self.selectors.retain(|n| n != name);
            self.strings.retain(|n| n != name);
            self
        }

        fn with_string(mut self, name: &str) -> Spec {
            self.strings.push(name.into());
            self
        }

        fn with_export(mut self, name: &str) -> Spec {
            self.exports.push(name.into());
            self
        }
    }

    fn u32s(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn name16(text: &str) -> [u8; 16] {
        let mut out = [0; 16];
        out[..text.len()].copy_from_slice(text.as_bytes());
        out
    }

    /// `value` as a ULEB128 of exactly four bytes, so offsets in the
    /// export trie are known before the nodes they point at are laid out.
    fn uleb4(value: u32) -> [u8; 4] {
        [0, 7, 14, 21].map(|shift| {
            let byte = ((value >> shift) & 0x7F) as u8;
            if shift == 21 { byte } else { byte | 0x80 }
        })
    }

    /// An export trie with each of `names` on its own edge from the root.
    fn trie(names: &[String]) -> Vec<u8> {
        let root_len: usize = 2 + names.iter().map(|n| n.len() + 1 + 4).sum::<usize>();
        // Each leaf: terminal size, flags 0, address, no children.
        const LEAF_LEN: usize = 4;
        let mut out = vec![0, names.len() as u8];
        for (i, name) in names.iter().enumerate() {
            out.extend(name.as_bytes());
            out.push(0);
            out.extend(uleb4((root_len + i * LEAF_LEN) as u32));
        }
        for i in 0..names.len() {
            out.extend([2, 0, (i as u8) & 0x7F, 0]);
        }
        out
    }

    /// A thin 64-bit dylib for `cpu` holding what `spec` lists.
    fn thin(cpu: (u32, u32), spec: &Spec) -> Vec<u8> {
        let joined = |names: &[String]| -> Vec<u8> {
            names
                .iter()
                .flat_map(|n| [n.as_bytes(), &[0]].concat())
                .collect()
        };
        let (cstrings, methnames) = (joined(&spec.strings), joined(&spec.selectors));
        let mut libraries: Vec<&str> = Vec::new();
        for (_, library) in &spec.imports {
            if !libraries.contains(&library.as_str()) {
                libraries.push(library);
            }
        }
        let dylib_len = |name: &str| (24 + name.len() + 1).next_multiple_of(8);
        let commands_len =
            (72 + 2 * 80) + 72 + libraries.iter().map(|l| dylib_len(l)).sum::<usize>() + 24 + 16;
        let data_at = (32 + commands_len).next_multiple_of(16);
        let cstring_at = data_at;
        let methname_at = cstring_at + cstrings.len();
        let symbols_at = (methname_at + methnames.len()).next_multiple_of(8);
        let mut strtab = vec![b' '];
        let mut symtab = Vec::new();
        for (name, library) in &spec.imports {
            let ordinal = libraries.iter().position(|l| l == library).unwrap() as u16 + 1;
            symtab.extend(u32s(&[strtab.len() as u32]));
            symtab.extend([N_EXT, 0]);
            symtab.extend((ordinal << 8).to_le_bytes());
            symtab.extend(0u64.to_le_bytes());
            strtab.extend(name.as_bytes());
            strtab.push(0);
        }
        let strings_at = symbols_at + symtab.len();
        let trie_at = strings_at + strtab.len();
        let trie = trie(&spec.exports);
        let end = trie_at + trie.len();

        let mut commands = u32s(&[LC_SEGMENT_64, 72 + 2 * 80]);
        commands.extend(name16("__TEXT"));
        // __TEXT runs from the header to the end of its sections.
        let text_len = symbols_at as u64;
        commands.extend([0, text_len, 0, text_len].map(u64::to_le_bytes).concat());
        commands.extend(u32s(&[5, 5, 2, 0]));
        for (section, at, len) in [
            ("__cstring", cstring_at, cstrings.len()),
            ("__objc_methname", methname_at, methnames.len()),
        ] {
            commands.extend(name16(section));
            commands.extend(name16("__TEXT"));
            commands.extend([at as u64, len as u64].map(u64::to_le_bytes).concat());
            commands.extend(u32s(&[at as u32, 0, 0, 0, 2, 0, 0, 0]));
        }
        commands.extend(u32s(&[LC_SEGMENT_64, 72]));
        commands.extend(name16("__LINKEDIT"));
        let (le, ll) = (symbols_at as u64, (end - symbols_at) as u64);
        commands.extend([le, ll, le, ll].map(u64::to_le_bytes).concat());
        commands.extend(u32s(&[1, 1, 0, 0]));
        for library in &libraries {
            let len = dylib_len(library);
            let mut command = u32s(&[LC_LOAD_DYLIB, len as u32, 24, 2, 0x10000, 0x10000]);
            command.extend(library.as_bytes());
            command.resize(len, 0);
            commands.extend(command);
        }
        commands.extend(u32s(&[
            LC_SYMTAB,
            24,
            symbols_at as u32,
            spec.imports.len() as u32,
            strings_at as u32,
            strtab.len() as u32,
        ]));
        commands.extend(u32s(&[
            LC_DYLD_EXPORTS_TRIE,
            16,
            trie_at as u32,
            trie.len() as u32,
        ]));
        assert_eq!(commands.len(), commands_len);

        let ncmds = 3 + libraries.len() as u32 + 1;
        let mut out = u32s(&[
            MH_MAGIC_64,
            cpu.0,
            cpu.1,
            MH_DYLIB,
            ncmds,
            commands_len as u32,
            FLAGS,
            0,
        ]);
        out.extend(commands);
        out.resize(data_at, 0);
        out.extend(cstrings);
        out.extend(methnames);
        out.resize(symbols_at, 0);
        out.extend(symtab);
        out.extend(strtab);
        out.extend(trie);
        out
    }

    /// Where [`universal`] aligns each slice.
    const SLICE_ALIGN: usize = 0x1000;

    /// A universal file of `slices`, each `(cpu, spec)`.
    fn universal(slices: &[((u32, u32), Spec)]) -> Vec<u8> {
        fat(slices, false)
    }

    /// A universal file of `slices`, its header in the 64-bit form when
    /// `wide`, which gives offsets and sizes in 64 bits.
    fn fat(slices: &[((u32, u32), Spec)], wide: bool) -> Vec<u8> {
        let thin: Vec<_> = slices
            .iter()
            .map(|(cpu, spec)| (*cpu, thin(*cpu, spec)))
            .collect();
        let magic = if wide { FAT_MAGIC_64 } else { FAT_MAGIC };
        let mut out = [magic, thin.len() as u32].map(u32::to_be_bytes).concat();
        let mut at = SLICE_ALIGN;
        let mut placed = Vec::new();
        for (cpu, bytes) in &thin {
            out.extend([cpu.0, cpu.1].map(u32::to_be_bytes).concat());
            if wide {
                out.extend(
                    [at as u64, bytes.len() as u64]
                        .map(u64::to_be_bytes)
                        .concat(),
                );
                // The alignment, then a reserved field.
                out.extend(
                    [SLICE_ALIGN.trailing_zeros(), 0]
                        .map(u32::to_be_bytes)
                        .concat(),
                );
            } else {
                let fields = [at as u32, bytes.len() as u32, SLICE_ALIGN.trailing_zeros()];
                out.extend(fields.map(u32::to_be_bytes).concat());
            }
            placed.push(at);
            at = (at + bytes.len()).next_multiple_of(SLICE_ALIGN);
        }
        for ((_, bytes), at) in thin.iter().zip(placed) {
            out.resize(at, 0);
            out.extend(bytes);
        }
        out
    }

    /// A universal D3DMetal with `x86` and `arm` slices, written to a file.
    fn d3dmetal(dir: &Path, file: &str, x86: Spec, arm: Spec) -> PathBuf {
        let path = dir.join(file);
        fs::write(&path, universal(&[(CPU_X86_64, x86), (CPU_ARM64, arm)])).unwrap();
        path
    }

    fn lines_with<'a>(report: &'a str, verdict: &str) -> Vec<&'a str> {
        report.lines().filter(|l| l.starts_with(verdict)).collect()
    }

    #[test]
    fn a_build_with_every_name_passes() {
        let dir = tempdir();
        let path = d3dmetal(dir.path(), "D3DMetal", Spec::complete(), Spec::complete());
        let report = check(&path, None).unwrap();
        let each = EXPORTS.len() + 1 + SELECTORS.len() + STRINGS.len();
        assert_eq!(lines_with(&report, "ok").len(), 2 * each, "{report}");
        assert!(
            report.contains("ok       arm64   export   _nvapi_QueryInterface"),
            "{report}"
        );
        assert!(
            report.ends_with("every name cuvee-d3dmetal.dylib relies on is there"),
            "{report}"
        );
        assert!(lines_with(&report, "notice").is_empty(), "{report}");
    }

    /// One case per kind of name a build can lose, each from one slice.
    #[test]
    fn a_missing_name_fails_naming_it_and_its_slice() {
        for (name, kind) in [
            ("_NVSDK_NGX_D3D12_Shutdown1", "export"),
            (INTERPOLATOR_CLASS, "import"),
            ("encodeToCommandBuffer:", "selector"),
            ("nvngx_dlssg.dll", "string"),
        ] {
            let dir = tempdir();
            let path = d3dmetal(
                dir.path(),
                "D3DMetal",
                Spec::complete(),
                Spec::complete().without(name),
            );
            let report = check(&path, None).unwrap_err();
            assert_eq!(
                lines_with(&report, "missing"),
                [format!("missing  arm64   {kind:<9}{name}")],
                "{report}"
            );
            assert!(
                report.ends_with("1 name cuvee-d3dmetal.dylib relies on is missing or changed"),
                "{report}"
            );
        }
    }

    #[test]
    fn the_interpolator_class_from_another_library_is_a_change() {
        let dir = tempdir();
        let mut moved = Spec::complete();
        moved.imports = vec![(INTERPOLATOR_CLASS.into(), "/usr/lib/libOther.dylib".into())];
        let path = d3dmetal(dir.path(), "D3DMetal", moved, Spec::complete());
        let report = check(&path, None).unwrap_err();
        assert_eq!(
            lines_with(&report, "changed"),
            [format!(
                "changed  x86_64  import   {INTERPOLATOR_CLASS}: now from /usr/lib/libOther.dylib, not MetalFX"
            )],
            "{report}"
        );
    }

    #[test]
    fn a_universal_file_with_a_64_bit_header_is_read() {
        let dir = tempdir();
        let path = dir.path().join("D3DMetal");
        let slices = [
            (CPU_X86_64, Spec::complete()),
            (CPU_ARM64, Spec::complete()),
        ];
        fs::write(&path, fat(&slices, true)).unwrap();
        let report = check(&path, None).unwrap();
        let each = EXPORTS.len() + 1 + SELECTORS.len() + STRINGS.len();
        assert_eq!(lines_with(&report, "ok").len(), 2 * each, "{report}");
    }

    #[test]
    fn a_missing_slice_fails() {
        let dir = tempdir();
        let path = dir.path().join("D3DMetal");
        fs::write(&path, thin(CPU_X86_64, &Spec::complete())).unwrap();
        let report = check(&path, None).unwrap_err();
        assert_eq!(
            lines_with(&report, "missing"),
            ["missing  arm64   slice    : the file has no such slice"],
            "{report}"
        );
        assert_eq!(
            lines_with(&report, "ok").len(),
            EXPORTS.len() + 1 + SELECTORS.len() + STRINGS.len()
        );
    }

    #[test]
    fn a_key_the_library_answers_is_a_notice_not_a_failure() {
        let dir = tempdir();
        let path = d3dmetal(
            dir.path(),
            "D3DMetal",
            Spec::complete(),
            Spec::complete().with_string("DLSSG.MultiFrameCountMax"),
        );
        let report = check(&path, None).unwrap();
        assert_eq!(
            lines_with(&report, "notice"),
            [
                "notice   arm64   string   DLSSG.MultiFrameCountMax: D3DMetal now holds a key the library answers in its place"
            ],
            "{report}"
        );
    }

    #[test]
    fn an_earlier_build_shows_watched_names_that_came_or_went() {
        let dir = tempdir();
        let old = d3dmetal(
            dir.path(),
            "old",
            Spec::complete().with_export("_NVSDK_NGX_D3D12_Gone"),
            Spec::complete(),
        );
        let new = d3dmetal(
            dir.path(),
            "new",
            Spec::complete()
                .with_string("DLSSG.NewKey")
                .with_export("_unwatched_new"),
            Spec::complete().with_export("_NVSDK_NGX_D3D12_New"),
        );
        let report = check(&new, Some(&old)).unwrap();
        let changes: Vec<&str> = report
            .lines()
            .filter(|l| l.starts_with("added") || l.starts_with("removed"))
            .collect();
        assert_eq!(
            changes,
            [
                "removed  x86_64  export   _NVSDK_NGX_D3D12_Gone",
                "added    x86_64  string   DLSSG.NewKey",
                "added    arm64   export   _NVSDK_NGX_D3D12_New",
            ],
            "{report}"
        );
    }

    #[test]
    fn an_earlier_build_without_a_slice_is_a_notice() {
        let dir = tempdir();
        let old = dir.path().join("old");
        fs::write(&old, thin(CPU_X86_64, &Spec::complete())).unwrap();
        let new = d3dmetal(dir.path(), "new", Spec::complete(), Spec::complete());
        let report = check(&new, Some(&old)).unwrap();
        assert_eq!(
            lines_with(&report, "notice"),
            ["notice   arm64   slice    : only one of the builds has it"],
            "{report}"
        );
    }

    #[test]
    fn a_file_that_is_no_mach_o_is_refused() {
        let dir = tempdir();
        let path = dir.path().join("D3DMetal");
        fs::write(&path, b"#!/bin/sh\n").unwrap();
        let error = check(&path, None).unwrap_err();
        assert!(
            error.starts_with(&format!("{}: ", path.display())),
            "{error}"
        );
    }

    /// A framework folder as GPTK ships it, under `parent`.
    fn framework(parent: &Path) -> PathBuf {
        let framework = parent.join(FRAMEWORK);
        fs::create_dir_all(&framework).unwrap();
        d3dmetal(&framework, BINARY, Spec::complete(), Spec::complete());
        framework
    }

    #[test]
    fn a_framework_or_a_folder_with_one_names_its_binary() {
        let dir = tempdir();
        let framework = framework(&dir.path().join("redist/lib/external"));
        let binary = framework.join(BINARY);
        assert_eq!(super::binary(&binary).unwrap(), binary);
        assert_eq!(super::binary(&framework).unwrap(), binary);
        assert_eq!(super::binary(dir.path()).unwrap(), binary);
        // A link to the framework is not a second one.
        std::os::unix::fs::symlink(&framework, dir.path().join(FRAMEWORK)).unwrap();
        assert_eq!(super::binary(dir.path()).unwrap(), binary);
    }

    #[test]
    fn a_folder_with_several_frameworks_is_refused_naming_them() {
        let dir = tempdir();
        let a = framework(&dir.path().join("a"));
        let b = framework(&dir.path().join("b"));
        let error = super::binary(dir.path()).unwrap_err();
        assert_eq!(
            error,
            format!(
                "{} holds several {FRAMEWORK}; name one:\n  {}\n  {}",
                dir.path().display(),
                a.display(),
                b.display()
            )
        );
    }

    #[test]
    fn a_folder_without_a_framework_is_refused() {
        let dir = tempdir();
        let deep = (0..SEARCH_DEPTH).fold(dir.path().to_owned(), |p, i| p.join(i.to_string()));
        framework(&deep);
        assert_eq!(
            super::binary(dir.path()).unwrap_err(),
            format!("{} holds no {FRAMEWORK}", dir.path().display())
        );
        // One folder less deep is found.
        let shallow = (2..SEARCH_DEPTH).fold(dir.path().join("x"), |p, i| p.join(i.to_string()));
        let found = framework(&shallow);
        assert_eq!(super::binary(dir.path()).unwrap(), found.join(BINARY));
    }

    #[test]
    fn a_framework_without_its_binary_or_a_missing_path_is_refused() {
        let dir = tempdir();
        let empty = dir.path().join(FRAMEWORK);
        fs::create_dir(&empty).unwrap();
        assert_eq!(
            super::binary(&empty).unwrap_err(),
            format!("{} has no {BINARY}", empty.display())
        );
        let nothing = dir.path().join("nothing");
        assert_eq!(
            super::binary(&nothing).unwrap_err(),
            format!("{} is neither a file nor a folder", nothing.display())
        );
    }
}
