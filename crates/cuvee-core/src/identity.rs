//! The GPU a runner is made to report, as one value every patch site and
//! bottle setting is derived from.

use crate::error::{Error, Result};

/// NVIDIA's PCI vendor id.
pub(crate) const NVIDIA_VENDOR_ID: u16 = 0x10DE;

/// NV_GPU_ARCHITECTURE_* and NV_GPU_ARCH_IMPLEMENTATION_* from NVIDIA's
/// nvapi.h, as NvAPI_GPU_GetArchInfo returns them.
///
/// Values from nvapi.h at github.com/NVIDIA/nvapi commit 51e5aae
/// (2026-11-10): the architectures at lines 2770-2771, the implementations
/// at lines 2870-2874. NVIDIA publishes implementations for no other Ada or
/// Blackwell chip, which is why no other card can be offered.
pub(crate) mod arch {
    /// AD100: the RTX 40 series.
    pub(crate) const AD100: u32 = 0x190;
    /// AD102: the RTX 4090 chip.
    pub(crate) const AD102: u32 = 0x2;
    /// AD103: the RTX 4080 chip.
    pub(crate) const AD103: u32 = 0x3;
    /// AD104: the RTX 4070 chip, and what D3DMetal 4.0b3 reports out of the
    /// box.
    pub(crate) const AD104: u32 = 0x4;
    /// GB200: the RTX 50 series.
    pub(crate) const GB200: u32 = 0x1B0;
    /// GB202: the RTX 5090 chip.
    pub(crate) const GB202: u32 = 0x2;
}

/// A card a runner can be made to report: a desktop GeForce whose every
/// value has a source, and whose names fit every patch site. A card that
/// does not fit is not offered, never shortened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Card {
    Rtx4090,
    Rtx5090,
    Rtx4070,
    Rtx4080,
}

impl Card {
    /// Every card, in the order the window offers them: the RTX 4090 and
    /// RTX 5090 first.
    pub const ALL: [Card; 4] = [Card::Rtx4090, Card::Rtx5090, Card::Rtx4070, Card::Rtx4080];

    /// The card every runner reports until another is picked.
    pub const DEFAULT: Card = Card::Rtx4090;

    /// The values that make this card, each from its source.
    ///
    /// PCI device ids and chips from pci.ids (pci-ids.ucw.cz, Last-Modified
    /// 2026-12-02), desktop GeForce entries: 2684 AD102 RTX 4090, 2704 AD103
    /// RTX 4080, 2786 AD104 RTX 4070, 2B85 GB202 RTX 5090. Where pci.ids
    /// lists a model on two chips (the RTX 4080 also on AD102, the RTX 4070
    /// also on AD103), the id is the one on the chip nvapi.h gives an
    /// implementation for. The names are NVIDIA's Windows device names.
    const fn values(self) -> CardValues {
        match self {
            Card::Rtx4090 => CardValues {
                name: "NVIDIA GeForce RTX 4090",
                device_id: 0x2684,
                nvapi_name: "RTX 4090",
                architecture: arch::AD100,
                implementation: arch::AD102,
            },
            Card::Rtx5090 => CardValues {
                name: "NVIDIA GeForce RTX 5090",
                device_id: 0x2B85,
                nvapi_name: "RTX 5090",
                architecture: arch::GB200,
                implementation: arch::GB202,
            },
            Card::Rtx4070 => CardValues {
                name: "NVIDIA GeForce RTX 4070",
                device_id: 0x2786,
                nvapi_name: "RTX 4070",
                architecture: arch::AD100,
                implementation: arch::AD104,
            },
            Card::Rtx4080 => CardValues {
                name: "NVIDIA GeForce RTX 4080",
                device_id: 0x2704,
                nvapi_name: "RTX 4080",
                architecture: arch::AD100,
                implementation: arch::AD103,
            },
        }
    }

    /// Where the card is in [`Card::ALL`] and in each kind's identities,
    /// which list the cards in the order they are declared.
    pub fn index(self) -> usize {
        self as usize
    }

    /// The card's short name, as NVAPI gives it: `RTX 4090`.
    pub fn short_name(self) -> &'static str {
        self.values().nvapi_name
    }
}

/// What a card is, apart from the driver a runner kind reports with it.
struct CardValues {
    name: &'static str,
    device_id: u16,
    nvapi_name: &'static str,
    architecture: u32,
    implementation: u32,
}

/// `card` with `driver` and `branch`.
const fn with_driver(card: Card, driver: DriverVersion, branch: &'static str) -> GpuIdentity {
    let v = card.values();
    GpuIdentity {
        name: v.name,
        vendor_id: NVIDIA_VENDOR_ID,
        device_id: v.device_id,
        nvapi_name: v.nvapi_name,
        driver,
        branch,
        architecture: v.architecture,
        implementation: v.implementation,
    }
}

/// The driver Cuvee's identities report: 999.99, the highest number a
/// driver's five digits hold, so no driver a game asks for is newer.
const CUVEE_DRIVER: DriverVersion = DriverVersion(99_999);
/// CrossOver's branch for that driver.
const CROSSOVER_BRANCH: &str = "r999_99";
/// Yaagl's branch: DXMT answers r<NVAPI_SDK_VERSION>_000, and its NVAPI
/// headers are 57218, so DXMT's NVAPI as shipped agrees with Yaagl's Wine.
const YAAGL_BRANCH: &str = "r57218_000";

/// CrossOver's identity for each card, in the order of [`Card::ALL`].
pub(crate) const CROSSOVER_IDENTITIES: [GpuIdentity; 4] = [
    with_driver(Card::ALL[0], CUVEE_DRIVER, CROSSOVER_BRANCH),
    with_driver(Card::ALL[1], CUVEE_DRIVER, CROSSOVER_BRANCH),
    with_driver(Card::ALL[2], CUVEE_DRIVER, CROSSOVER_BRANCH),
    with_driver(Card::ALL[3], CUVEE_DRIVER, CROSSOVER_BRANCH),
];

/// Yaagl's identity for each card, in the order of [`Card::ALL`].
pub(crate) const YAAGL_IDENTITIES: [GpuIdentity; 4] = [
    with_driver(Card::ALL[0], CUVEE_DRIVER, YAAGL_BRANCH),
    with_driver(Card::ALL[1], CUVEE_DRIVER, YAAGL_BRANCH),
    with_driver(Card::ALL[2], CUVEE_DRIVER, YAAGL_BRANCH),
    with_driver(Card::ALL[3], CUVEE_DRIVER, YAAGL_BRANCH),
];

/// Room for the card name in winemac.so: three 8-byte immediates, one byte
/// of which is the terminator.
pub(crate) const MAX_NAME_LEN: usize = 23;

/// NvAPI_GPU_GetFullName's answer in D3DMetal is one 8-byte immediate.
pub(crate) const NVAPI_NAME_LEN: usize = 8;

/// A branch string such as `r616_41`, stored with its terminator in one
/// 8-byte immediate.
pub(crate) const BRANCH_LEN: usize = 7;

/// Major and minor fields of the Windows-style driver version strings this
/// engine writes. NVIDIA's own strings for the 5xx and 6xx drivers start
/// with `32.0`.
const WINDOWS_DRIVER_PREFIX: &str = "32.0";

/// An NVIDIA driver version in hundredths: 999.99 is 99999. NVAPI reports
/// exactly this number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DriverVersion(pub u32);

/// Five digits: the Windows string keeps the last five, and the strings it
/// replaces in place are exactly that long.
const DRIVER_DIGITS: std::ops::RangeInclusive<u32> = 10_000..=99_999;

impl DriverVersion {
    /// The number NVAPI returns.
    pub fn nvapi(self) -> u32 {
        self.0
    }

    /// The Windows-style string, as the registry and WMI carry it: the last
    /// five digits hold the NVIDIA number, so 999.99 is `32.0.19.9999`
    /// (x.y.1D.DDDD).
    pub fn windows_string(self) -> Result<String> {
        self.check()?;
        let digits = format!("{:05}", self.0);
        let (first, rest) = digits.split_at(1);
        Ok(format!("{WINDOWS_DRIVER_PREFIX}.1{first}.{rest}"))
    }

    /// NVIDIA's branch name for this release: 999.99 is `r999_99`.
    pub fn branch(self) -> Result<String> {
        self.check()?;
        Ok(format!("r{}_{:02}", self.0 / 100, self.0 % 100))
    }

    fn check(self) -> Result<()> {
        if DRIVER_DIGITS.contains(&self.0) {
            Ok(())
        } else {
            Err(Error::Identity {
                why: format!("driver {} does not have five digits", self.0),
            })
        }
    }
}

/// What a runner reports as its GPU. Every number appears here once; patch
/// sites, the list of earlier identities and bottle settings all derive
/// from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuIdentity {
    /// Shown by DXGI, the Windows device list and WMI.
    pub name: &'static str,
    pub vendor_id: u16,
    pub device_id: u16,
    /// NvAPI_GPU_GetFullName's answer in D3DMetal.
    pub nvapi_name: &'static str,
    pub driver: DriverVersion,
    /// Branch string NVAPI returns beside the driver number.
    pub branch: &'static str,
    pub architecture: u32,
    pub implementation: u32,
}

impl GpuIdentity {
    /// CrossOver's identity for the RTX 5090, the card it reported before
    /// a card could be picked.
    pub const CROSSOVER: GpuIdentity = with_driver(Card::Rtx5090, CUVEE_DRIVER, CROSSOVER_BRANCH);

    /// Yaagl's identity for the RTX 4090: the card DXMT's own NVAPI
    /// describes once its NVIDIA extension is on (nvapi.cpp: GetFullName,
    /// GetArchInfo, GetDriverAndBranchVersion), with the RTX 4090's real PCI
    /// id, which DXMT itself does not report. DXGI's CheckInterfaceSupport
    /// keeps answering 65535.65535.65535.65535, which is DXMT's own answer.
    pub const YAAGL: GpuIdentity = with_driver(Card::Rtx4090, CUVEE_DRIVER, YAAGL_BRANCH);

    /// The card name, padded with zeros to the three immediates winemac.so
    /// stores it in.
    pub(crate) fn winemac_name(&self) -> Result<[u8; MAX_NAME_LEN + 1]> {
        fixed_ascii(self.name, "card name")
    }

    pub(crate) fn nvapi_name_bytes(&self) -> Result<[u8; NVAPI_NAME_LEN]> {
        let bytes = self.nvapi_name.as_bytes();
        if self.nvapi_name.is_ascii() && bytes.len() == NVAPI_NAME_LEN {
            let mut out = [0; NVAPI_NAME_LEN];
            out.copy_from_slice(bytes);
            Ok(out)
        } else {
            Err(Error::Identity {
                why: format!("NVAPI name {:?} is not 8 ASCII characters", self.nvapi_name),
            })
        }
    }

    /// The branch string with its terminator.
    pub(crate) fn branch_bytes(&self) -> Result<[u8; BRANCH_LEN + 1]> {
        if self.branch.len() == BRANCH_LEN {
            fixed_ascii(self.branch, "branch string")
        } else {
            Err(Error::Identity {
                why: format!("branch {:?} is not 7 characters", self.branch),
            })
        }
    }

    /// The Windows driver string with its terminator.
    pub(crate) fn driver_string_bytes(&self) -> Result<Vec<u8>> {
        let mut bytes = self.driver.windows_string()?.into_bytes();
        bytes.push(0);
        Ok(bytes)
    }
}

/// A field some earlier tool left as the vendor shipped it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    /// The branch strings NVAPI returns in D3DMetal.
    D3DMetalBranch,
    /// The device id in D3DMetal's vendor table.
    D3DMetalTableDeviceId,
}

/// An identity an earlier tool wrote, and the fields it did not write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EarlierIdentity {
    pub identity: GpuIdentity,
    pub untouched: &'static [Field],
}

impl EarlierIdentity {
    /// The card this identity names, by its PCI device id, when it is one
    /// Cuvee offers.
    pub(crate) fn card(&self) -> Option<Card> {
        Card::ALL
            .into_iter()
            .find(|card| card.values().device_id == self.identity.device_id)
    }

    pub(crate) fn touched(&self, field: Option<Field>) -> bool {
        field.is_none_or(|f| !self.untouched.contains(&f))
    }
}

/// Identities earlier tools wrote into CrossOver. A file patched with one
/// of them is recognised and moved to [`GpuIdentity::CROSSOVER`].
pub(crate) const CROSSOVER_EARLIER: &[EarlierIdentity] = &[
    // The first patch scripts: driver 621.24; D3DMetal's branch strings and
    // vendor-table device id left as shipped.
    EarlierIdentity {
        identity: GpuIdentity {
            name: "NVIDIA GeForce RTX 5090",
            vendor_id: NVIDIA_VENDOR_ID,
            device_id: 0x2B85,
            nvapi_name: "RTX 5090",
            driver: DriverVersion(62_124),
            branch: "r621_24",
            architecture: arch::GB200,
            implementation: arch::GB202,
        },
        untouched: &[Field::D3DMetalBranch, Field::D3DMetalTableDeviceId],
    },
];

/// `text` as ASCII, zero-padded to `N` bytes with at least one zero.
fn fixed_ascii<const N: usize>(text: &str, what: &str) -> Result<[u8; N]> {
    let bytes = text.as_bytes();
    if !text.is_ascii() || bytes.len() >= N {
        return Err(Error::Identity {
            why: format!("{what} {text:?} must be ASCII and shorter than {N} bytes"),
        });
    }
    let mut out = [0; N];
    out[..bytes.len()].copy_from_slice(bytes);
    Ok(out)
}

/// What tests written before cards could be picked need.
#[cfg(test)]
pub(crate) mod testing {
    use std::path::PathBuf;

    use super::Card;

    /// Each runner at `paths` with the card its kind reported before a
    /// card could be picked: the RTX 4090 for a Yaagl folder, the RTX 5090
    /// for anything else.
    pub(crate) fn legacy_cards(paths: &[PathBuf]) -> Vec<(PathBuf, Card)> {
        paths
            .iter()
            .map(|path| {
                let card = if crate::yaagl::inspect(path).is_some() {
                    Card::Rtx4090
                } else {
                    Card::Rtx5090
                };
                (path.clone(), card)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn driver_999_99_is_32_0_19_9999() {
        assert_eq!(
            DriverVersion(99_999).windows_string().unwrap(),
            "32.0.19.9999"
        );
    }

    #[test]
    fn windows_string_matches_nvidia_s_own_strings() {
        // NVIDIA 621.24 ships as 32.0.16.2124 and 576.02 as 32.0.15.7602.
        assert_eq!(
            DriverVersion(62_124).windows_string().unwrap(),
            "32.0.16.2124"
        );
        assert_eq!(
            DriverVersion(57_602).windows_string().unwrap(),
            "32.0.15.7602"
        );
    }

    #[test]
    fn windows_string_is_as_long_as_the_strings_it_replaces() {
        let new = DriverVersion(99_999).windows_string().unwrap();
        assert_eq!(new.len(), "35.0.15.6094".len());
        assert_eq!(new.len(), "32.0.16.1656".len());
    }

    #[test]
    fn branch_of_999_99_is_r999_99() {
        assert_eq!(DriverVersion(99_999).branch().unwrap(), "r999_99");
        assert_eq!(
            GpuIdentity::CROSSOVER.branch,
            GpuIdentity::CROSSOVER.driver.branch().unwrap()
        );
        for earlier in CROSSOVER_EARLIER {
            assert_eq!(
                earlier.identity.branch,
                earlier.identity.driver.branch().unwrap()
            );
        }
    }

    #[test]
    fn driver_without_five_digits_is_refused() {
        assert!(DriverVersion(9_999).windows_string().is_err());
        assert!(DriverVersion(100_000).branch().is_err());
    }

    #[test]
    fn crossover_identity_fits_every_site() {
        let id = GpuIdentity::CROSSOVER;
        assert_eq!(
            &id.winemac_name().unwrap()[..23],
            b"NVIDIA GeForce RTX 5090"
        );
        assert_eq!(&id.nvapi_name_bytes().unwrap(), b"RTX 5090");
        assert_eq!(&id.branch_bytes().unwrap(), b"r999_99\0");
        assert_eq!(id.driver_string_bytes().unwrap(), b"32.0.19.9999\0");
    }

    #[test]
    fn yaagl_identity_fits_wine_s_sites() {
        let id = GpuIdentity::YAAGL;
        assert_eq!(
            &id.winemac_name().unwrap()[..23],
            b"NVIDIA GeForce RTX 4090"
        );
        assert_eq!(id.driver_string_bytes().unwrap(), b"32.0.19.9999\0");
    }

    #[test]
    fn every_card_fits_every_site_for_every_kind() {
        for identities in [&CROSSOVER_IDENTITIES, &YAAGL_IDENTITIES] {
            for id in identities {
                assert!(id.winemac_name().is_ok(), "{}", id.name);
                assert!(id.nvapi_name_bytes().is_ok(), "{}", id.nvapi_name);
                assert!(id.driver_string_bytes().is_ok(), "{}", id.name);
            }
        }
        // Only D3DMetal, which only CrossOver has, holds the branch in
        // seven characters; DXMT keeps its own branch's length.
        for id in &CROSSOVER_IDENTITIES {
            assert!(id.branch_bytes().is_ok(), "{}", id.branch);
        }
    }

    #[test]
    fn each_card_carries_its_cited_values() {
        let values = |card: Card| {
            let id = &CROSSOVER_IDENTITIES[card.index()];
            (
                id.device_id,
                id.nvapi_name,
                id.architecture,
                id.implementation,
            )
        };
        assert_eq!(
            values(Card::Rtx4090),
            (0x2684, "RTX 4090", arch::AD100, arch::AD102)
        );
        assert_eq!(
            values(Card::Rtx5090),
            (0x2B85, "RTX 5090", arch::GB200, arch::GB202)
        );
        assert_eq!(
            values(Card::Rtx4070),
            (0x2786, "RTX 4070", arch::AD100, arch::AD104)
        );
        assert_eq!(
            values(Card::Rtx4080),
            (0x2704, "RTX 4080", arch::AD100, arch::AD103)
        );
        for card in Card::ALL {
            let id = &CROSSOVER_IDENTITIES[card.index()];
            assert_eq!(id.name, format!("NVIDIA GeForce {}", id.nvapi_name));
            assert_eq!(card.short_name(), id.nvapi_name);
        }
    }

    #[test]
    fn the_kinds_differ_only_in_the_branch() {
        for card in Card::ALL {
            let crossover = &CROSSOVER_IDENTITIES[card.index()];
            let yaagl = &YAAGL_IDENTITIES[card.index()];
            assert_eq!(crossover.branch, "r999_99");
            assert_eq!(yaagl.branch, "r57218_000");
            assert_eq!(
                GpuIdentity {
                    branch: crossover.branch,
                    ..yaagl.clone()
                },
                *crossover
            );
        }
    }

    #[test]
    fn the_picker_s_order_puts_the_rtx_4090_and_5090_first_and_4090_by_default() {
        assert_eq!(Card::ALL[..2], [Card::Rtx4090, Card::Rtx5090]);
        assert_eq!(Card::DEFAULT, Card::Rtx4090);
        for (index, card) in Card::ALL.into_iter().enumerate() {
            assert_eq!(card.index(), index);
        }
    }

    #[test]
    fn name_longer_than_winemac_holds_is_refused() {
        let id = GpuIdentity {
            name: "NVIDIA GeForce RTX 5090 Ti",
            ..GpuIdentity::CROSSOVER
        };
        assert!(id.winemac_name().is_err());
    }

    #[test]
    fn nvapi_name_of_wrong_length_is_refused() {
        let id = GpuIdentity {
            nvapi_name: "RTX 5090D",
            ..GpuIdentity::CROSSOVER
        };
        assert!(id.nvapi_name_bytes().is_err());
    }
}
