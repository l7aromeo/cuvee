//! The GPU a runner is made to report, as one value every patch site and
//! bottle setting is derived from.

use crate::error::{Error, Result};

/// NVIDIA's PCI vendor id.
pub const NVIDIA_VENDOR_ID: u16 = 0x10DE;

/// NV_GPU_ARCHITECTURE_* and NV_GPU_ARCH_IMPLEMENTATION_* from NVIDIA's
/// nvapi.h, as NvAPI_GPU_GetArchInfo returns them.
pub mod arch {
    /// AD100: the RTX 40 series.
    pub const AD100: u32 = 0x190;
    /// AD102: the RTX 4090 chip.
    pub const AD102: u32 = 0x2;
    /// AD104: what D3DMetal 4.0b3 reports out of the box.
    pub const AD104: u32 = 0x4;
    /// GB200: the RTX 50 series.
    pub const GB200: u32 = 0x1B0;
    /// GB202: the RTX 5090 chip.
    pub const GB202: u32 = 0x2;
}

/// Room for the card name in winemac.so: three 8-byte immediates, one byte
/// of which is the terminator.
pub const MAX_NAME_LEN: usize = 23;

/// NvAPI_GPU_GetFullName's answer in D3DMetal is one 8-byte immediate.
pub const NVAPI_NAME_LEN: usize = 8;

/// A branch string such as `r616_41`, stored with its terminator in one
/// 8-byte immediate.
pub const BRANCH_LEN: usize = 7;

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
    /// What CrossOver is made to report.
    pub const CROSSOVER: GpuIdentity = GpuIdentity {
        name: "NVIDIA GeForce RTX 5090",
        vendor_id: NVIDIA_VENDOR_ID,
        device_id: 0x2B85,
        nvapi_name: "RTX 5090",
        driver: DriverVersion(99_999),
        branch: "r999_99",
        architecture: arch::GB200,
        implementation: arch::GB202,
    };

    /// What Yaagl is made to report: the card DXMT's own NVAPI describes
    /// once its NVIDIA extension is on (nvapi.cpp: GetFullName, GetArchInfo,
    /// GetDriverAndBranchVersion), with the RTX 4090's real PCI id, which
    /// DXMT itself does not report. DXGI's CheckInterfaceSupport keeps
    /// answering 65535.65535.65535.65535, which is DXMT's own answer.
    pub const YAAGL: GpuIdentity = GpuIdentity {
        name: "NVIDIA GeForce RTX 4090",
        vendor_id: NVIDIA_VENDOR_ID,
        device_id: 0x2684,
        nvapi_name: "RTX 4090",
        driver: DriverVersion(99_999),
        // DXMT answers r<NVAPI_SDK_VERSION>_000; its NVAPI headers are 57218.
        branch: "r57218_000",
        architecture: arch::AD100,
        implementation: arch::AD102,
    };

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
