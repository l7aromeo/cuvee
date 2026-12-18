//! The generator's compute passes, compiled ahead to DXIL.
//!
//! `shaders/interp.hlsl` is the source. `just ngx-shaders` compiles each
//! entry point with the open-source DirectX Shader Compiler, and the results
//! are committed beside it, so building the layer needs no shader compiler.
//! `just check-ngx-shaders` compiles them again and fails if any differs.
//! Each container carries the root signature (`RTS0`) and the validator's
//! signature, which D3DMetal requires.

/// One of the generator's passes, in the order a frame records them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// Empties the depth and index planes, once, before the first frame.
    Clear,
    /// Lands each source pixel's depth in every phase.
    SplatDepth,
    /// Lands the index of the source pixel whose depth won.
    SplatIndex,
    /// Blends or picks the two candidates and writes each phase's colour.
    Resolve,
    /// Fills the pixels no source landed on.
    Fill,
    /// Lays the game's UI layer over every phase.
    Composite,
}

impl Pass {
    /// Every pass, in recording order.
    pub const ALL: [Self; 6] = [
        Self::Clear,
        Self::SplatDepth,
        Self::SplatIndex,
        Self::Resolve,
        Self::Fill,
        Self::Composite,
    ];

    /// The pass's entry point in `interp.hlsl`.
    pub const fn entry(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::SplatDepth => "splat_depth",
            Self::SplatIndex => "splat_index",
            Self::Resolve => "resolve",
            Self::Fill => "fill",
            Self::Composite => "composite",
        }
    }

    /// The pass's DXIL container, as `just ngx-shaders` wrote it.
    pub const fn dxil(self) -> &'static [u8] {
        match self {
            Self::Clear => include_bytes!("../shaders/clear.dxil"),
            Self::SplatDepth => include_bytes!("../shaders/splat_depth.dxil"),
            Self::SplatIndex => include_bytes!("../shaders/splat_index.dxil"),
            Self::Resolve => include_bytes!("../shaders/resolve.dxil"),
            Self::Fill => include_bytes!("../shaders/fill.dxil"),
            Self::Composite => include_bytes!("../shaders/composite.dxil"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DXIL container's header: magic, digest, version, size, part count.
    const HEADER: usize = 32;

    fn u32_at(bytes: &[u8], at: usize) -> usize {
        let mut word = [0u8; 4];
        word.copy_from_slice(&bytes[at..at + 4]);
        u32::from_le_bytes(word) as usize
    }

    /// The container's parts, by four-character code.
    fn parts(container: &[u8]) -> Vec<(&[u8], &[u8])> {
        let count = u32_at(container, 28);
        (0..count)
            .map(|i| {
                let at = u32_at(container, HEADER + 4 * i);
                let size = u32_at(container, at + 4);
                (&container[at..at + 4], &container[at + 8..at + 8 + size])
            })
            .collect()
    }

    #[test]
    fn every_pass_is_a_whole_signed_container() {
        for pass in Pass::ALL {
            let container = pass.dxil();
            assert_eq!(&container[..4], b"DXBC", "{pass:?}");
            assert_eq!(u32_at(container, 24), container.len(), "{pass:?} size");
            // The validator writes the digest; an unsigned container has zeros,
            // and D3DMetal refuses it.
            assert!(
                container[4..20].iter().any(|&b| b != 0),
                "{pass:?} is not signed"
            );
        }
    }

    #[test]
    fn every_pass_holds_code_and_its_root_signature() {
        for pass in Pass::ALL {
            let names: Vec<&[u8]> = parts(pass.dxil())
                .into_iter()
                .map(|(name, _)| name)
                .collect();
            assert!(names.contains(&b"DXIL".as_slice()), "{pass:?}: {names:?}");
            assert!(names.contains(&b"RTS0".as_slice()), "{pass:?}: {names:?}");
        }
    }

    #[test]
    fn every_pass_shares_one_root_signature() {
        // The generator creates its root signature from the first pass and
        // binds it for all of them.
        let root = |pass: Pass| {
            parts(pass.dxil())
                .into_iter()
                .find(|(name, _)| *name == b"RTS0")
                .map(|(_, body)| body.to_vec())
        };
        for pass in Pass::ALL {
            assert_eq!(root(pass), root(Pass::Clear), "{pass:?}");
        }
    }

    #[test]
    fn each_pass_is_its_own_entry_point() {
        // The container names its entry point; a pass must hold its own and
        // no other pass's.
        let holds = |container: &[u8], name: &str| {
            let mut needle = name.as_bytes().to_vec();
            needle.push(0);
            container.windows(needle.len()).any(|w| w == needle)
        };
        for pass in Pass::ALL {
            for other in Pass::ALL {
                assert_eq!(
                    holds(pass.dxil(), other.entry()),
                    pass == other,
                    "{pass:?} and {}",
                    other.entry()
                );
            }
        }
    }

    #[test]
    fn the_shader_folder_holds_every_pass_and_nothing_else() {
        // `just ngx-shaders` names the passes too; a pass it compiles that
        // the layer does not embed, or the other way round, is a mistake.
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
        let mut found: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".dxil"))
            .collect();
        found.sort();
        let mut expected: Vec<String> = Pass::ALL
            .iter()
            .map(|pass| format!("{}.dxil", pass.entry()))
            .collect();
        expected.sort();
        assert_eq!(found, expected);
    }
}
