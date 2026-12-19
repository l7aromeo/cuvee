//! The loaded marker: a small text file the layer writes each time it
//! loads, so the app can tell that this layer, not the runner's own
//! `nvngx.dll`, is the one NGX loaded. CrossOver's compatibility rules can
//! redirect opens of `nvngx.dll`, so the bottle's files alone do not say.

use crate::ngx::EXPORTS;

/// Version of the marker's layout: `key value` lines, read by the app.
pub const FORMAT: u32 = 1;
/// Where the marker goes, inside the bottle, unless `CUVEE_NGX_MARKER` names
/// another path.
pub const DEFAULT_PATH: &str = r"C:\ProgramData\Cuvee\ngx-loaded.txt";
/// Where the real `nvngx.dll` is, unless `CUVEE_NGX_REAL` names another.
pub const DEFAULT_REAL: &str = r"C:\windows\system32\nvngx.dll";
/// The suffix of the file written before the rename that replaces the
/// marker in one step, so the app never reads half of one.
pub const WRITING_SUFFIX: &str = ".writing";

/// A moment in UTC, as Windows' `GetSystemTime` gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Utc {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

/// What a load found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded<'a> {
    pub at: Utc,
    /// This layer's own path.
    pub module: &'a str,
    /// The program's path; only its file name is written.
    pub process: &'a str,
    /// The real `nvngx.dll`'s path, or None when it did not load.
    pub real: Option<&'a str>,
    /// How many of the real file's exports were found.
    pub found: usize,
}

/// The marker's text.
pub fn text(l: &Loaded<'_>) -> String {
    let process = l.process.rsplit(['\\', '/']).next().unwrap_or(l.process);
    let t = l.at;
    format!(
        "format {FORMAT}\nloaded {:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z\nmodule {}\nprocess {process}\nreal {}\nforwarded {} of {EXPORTS}\n",
        t.year,
        t.month,
        t.day,
        t.hour,
        t.minute,
        t.second,
        l.module,
        l.real.unwrap_or("none"),
        l.found,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Utc = Utc {
        year: 2026,
        month: 3,
        day: 7,
        hour: 9,
        minute: 5,
        second: 2,
    };

    #[test]
    fn the_marker_says_what_loaded_where() {
        let l = Loaded {
            at: AT,
            module: r"C:\windows\system32\nvngx.dll",
            process: r"C:\Games\Sample\Game.exe",
            real: Some(r"C:\windows\system32\nvngx_real.dll"),
            found: 28,
        };
        assert_eq!(
            text(&l),
            "format 1\nloaded 2026-03-07T09:05:02Z\nmodule C:\\windows\\system32\\nvngx.dll\nprocess Game.exe\n\
             real C:\\windows\\system32\\nvngx_real.dll\nforwarded 28 of 28\n"
        );
    }

    #[test]
    fn a_missing_real_file_and_a_bare_process_name() {
        let l = Loaded {
            at: AT,
            module: "m",
            process: "Game.exe",
            real: None,
            found: 0,
        };
        let t = text(&l);
        assert!(t.contains("\nprocess Game.exe\n"), "{t}");
        assert!(t.contains("\nreal none\nforwarded 0 of 28\n"), "{t}");
    }
}
