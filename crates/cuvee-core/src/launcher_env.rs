//! Starting CrossOver's launcher apps with the bottle's variables.
//!
//! A game double-clicked in CrossOver, or opened from its launcher app in
//! `~/Applications/CrossOver`, starts through that app, whose helper runs
//! `bin/wine` with `--enable-alt-loader`: Wine then runs the game inside
//! that helper's process, so it keeps one Dock icon. The helper is `Menu
//! Helper`, or `Menu Helper arm64` in an Arm bottle's launcher app. macOS
//! started the process without the bottle's `[EnvironmentVariables]`, so a
//! variable read only when a process starts, such as Rosetta's
//! `ROSETTA_ADVERTISE_AVX`, is lost. Run with Options and Run Command go
//! without the alt loader and keep them.
//!
//! The patch adds a block to `bin/wine` right after it sets the bottle's
//! variables. On an alt-loader launch from a bottle that sets any, whose
//! parent is a launcher app's helper, it reads the environment that
//! parent started with. When a variable is missing there or differs, it
//! opens a new instance of the app with every variable set (`open -n
//! --env`), Metal's own aside, and exits; the new instance runs `bin/wine` again, which then
//! carries on with the alt loader as shipped.
//!
//! The rules, each tested in `launcher_env::tests`:
//!
//! 1. It reopens only when every condition above holds and the parent's
//!    environment can be read and holds something: a process LaunchServices
//!    starts always has some variables, so an empty read is a failed one.
//!    Anything else carries on as shipped, so the cost of a doubt is one
//!    launch without the variables.
//! 2. It never reopens a parent that holds [`MARKER`], which every reopen
//!    sets, so it cannot loop.
//! 3. Each variable is passed with the value `bin/wine` gave it, exactly,
//!    whatever it holds.
//! 4. The parent is a launcher app's helper only as exactly `Menu Helper`
//!    or `Menu Helper arm64` in its `Contents/MacOS`; any other name
//!    carries on as shipped.
//! 5. A launcher holding the block Cuvee 0.3.0 wrote, which knew only
//!    `Menu Helper`, or the one 0.4.0 wrote, which passed the HUD's
//!    variables, reads as patched by an earlier version: turning the patch
//!    on writes the current block, and turning it off puts the original
//!    back.
//! 6. The HUD's variables, every name starting `MTL_HUD_`, are neither
//!    compared nor passed, and `open` runs without them, since it passes
//!    its own environment on to the app as well. Metal reads its variables
//!    once, as the launcher app first lists the GPUs, before Wine sends it
//!    the game's: the others must be there at start or are lost. With the
//!    HUD's, the HUD opens Metal's shader cache then, before Cuvee's
//!    library can raise its limit. The library starts the HUD itself later
//!    instead, with the game's variables, which carry these. When `open`
//!    fails, `bin/wine` carries on with them all. Frame capture's
//!    `MTL_CAPTURE_ENABLED` opens the cache at start too, but is passed:
//!    its layer works only when there from the start, so such a launch
//!    keeps Metal's limit (#332).

use std::path::PathBuf;

use crate::reach::Reach;
use crate::report::{FileReport, FileState, Outcome, Report};
use crate::runner::Arch;
use crate::script::{self, Checker, Edit, Script, Side};

/// The marker's name, for the Perl text and [`MARKER`] alike.
macro_rules! marker {
    () => {
        "CUVEE_LAUNCHER_REOPENED"
    };
}

/// The variable every reopen sets, and the sign a launcher app was
/// reopened already: a reopen whose variables still read as missing or
/// different never reopens again. The helper hands the game only the
/// variables Wine sends it, so the game never sees this one.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the block names it through marker!, so only the tests read it here"
    )
)]
pub(crate) const MARKER: &str = marker!();

/// `bin/wine`'s line that sets the bottle's variables, which the block
/// goes after.
const LAUNCHER_ANCHOR: &str =
    "    CXBottle::set_environment($cxconfig, \"Bottle environment variables\");";

/// The block's lines, with `$helper` the regular expression the launcher
/// app's helper must match, after `Contents/MacOS/`, `$names` the lines
/// that narrow which of the bottle's variables it compares and passes, and
/// `$opening` the lines run right before `open`. Every version's block is
/// this one with its own `$helper`, `$names` and `$opening`, so they differ
/// in those alone.
macro_rules! block {
    ($helper:literal $(, $names:literal)* $(; $($opening:literal),+)?) => {
        &[
            "    # Cuvee: a game double-clicked in CrossOver runs inside its launcher app, which macOS started without",
            "    # Cuvee: the bottle's variables, so those read only at start, such as ROSETTA_ADVERTISE_AVX, are lost.",
            "    # Cuvee: the app is opened again with them, once; Menu Helper never passes the marker on to the game.",
            "    $cuvee::open //= \"/usr/bin/open\"; # Cuvee",
            "    $cuvee::read_process //= \\&cuvee::read_process; # Cuvee",
            "    if ($opt_enable_alt_loader) { # Cuvee",
            "        my $section = $cxconfig->get_section(\"EnvironmentVariables\"); # Cuvee",
            "        my @names = defined $section ? @{$section->get_field_list()} : (); # Cuvee",
            $($names,)*
            "        my ($path, $env) = $cuvee::read_process->(getppid()); # Cuvee",
            concat!(
                "        if (@names and $env and @$env and $path =~ m%^(.+\\.app)/Contents/MacOS/",
                $helper,
                "$%) { # Cuvee"
            ),
            "            my $app = $1; # Cuvee",
            "            my %had = map { /^([^=]*)=(.*)$/s ? (\"$1\", \"$2\") : () } @$env; # Cuvee",
            concat!(
                "            if (!exists $had{",
                marker!(),
                "} and grep { !exists $had{$_} or $had{$_} ne ($ENV{$_} // \"\") } @names) { # Cuvee"
            ),
            "                my @set = map { (\"--env\", \"$_=\" . ($ENV{$_} // \"\")) } @names; # Cuvee",
            $($($opening,)+)?
            concat!(
                "                exit 0 if system($cuvee::open, \"-n\", @set, \"--env\", \"",
                marker!(),
                "=1\", $app) == 0; # Cuvee"
            ),
            "            } # Cuvee",
            "        } # Cuvee",
            "    } # Cuvee",
            "    sub cuvee::read_process { # Cuvee",
            "        my ($pid) = @_; # Cuvee",
            "        my $sys_sysctl = 202; # Cuvee: SYS___sysctl, in macOS's sys/syscall.h",
            "        my $ctl_kern = 1; # Cuvee: CTL_KERN, in sys/sysctl.h",
            "        my $kern_procargs2 = 49; # Cuvee: KERN_PROCARGS2: argc, then the path, arguments and environment a process started with",
            "        my $mib = pack(\"i3\", $ctl_kern, $kern_procargs2, $pid); # Cuvee",
            "        my $size = pack(\"Q\", 0); # Cuvee",
            "        return if syscall($sys_sysctl, $mib, 3, 0, $size, 0, 0) != 0; # Cuvee",
            "        my $buffer = \"\\0\" x unpack(\"Q\", $size); # Cuvee",
            "        return if syscall($sys_sysctl, $mib, 3, $buffer, $size, 0, 0) != 0; # Cuvee",
            "        return cuvee::parse_process(substr($buffer, 0, unpack(\"Q\", $size))); # Cuvee",
            "    } # Cuvee",
            "    sub cuvee::parse_process { # Cuvee",
            "        my ($buffer) = @_; # Cuvee",
            "        return if length($buffer) < 4; # Cuvee",
            "        my $argc = unpack(\"i\", $buffer); # Cuvee",
            "        return unless substr($buffer, 4) =~ /^([^\\0]+)\\0+(.*)$/s; # Cuvee",
            "        my ($path, $rest) = ($1, $2); # Cuvee",
            "        my @strings = split(/\\0/, $rest, -1); # Cuvee",
            "        return if $argc < 0 or @strings < $argc; # Cuvee",
            "        splice @strings, 0, $argc; # Cuvee",
            "        my @env; # Cuvee",
            "        for (@strings) { last if $_ eq \"\"; push @env, $_; } # Cuvee",
            "        return ($path, \\@env); # Cuvee",
            "    } # Cuvee",
        ]
    };
}

/// The block `bin/wine` gets. Every line carries `# Cuvee` or starts with
/// it, so none is a line of the vendor's.
///
/// `$cuvee::open` and `$cuvee::read_process` are what the block runs: the
/// shipped block sets them to `/usr/bin/open` and its own reader, and the
/// tests set them first to fakes. The reader uses `sysctl(2)` through
/// Perl's `syscall`, which reads the environment a process started with
/// exactly; `ps -E` escapes some values and can be fooled by others.
///
/// The helper is `Menu Helper`, or `Menu Helper arm64` in an Arm bottle's
/// launcher app, which holds no other.
///
/// The HUD's variables, every name starting `MTL_HUD_`, are left out of the
/// reopen: out of the `--env` list, and out of the environment `open` runs
/// with, which it passes on to the app too, until it returns. Metal reads
/// its variables once, as the app first lists the GPUs, so the others are
/// passed; with the HUD's, the HUD opens Metal's shader cache then, before
/// Cuvee's library loads, and the cache keeps Metal's own limit. The game
/// still gets them, as Menu Helper sets every variable Wine sends it, and
/// Cuvee's library starts the HUD then.
pub(crate) const LAUNCHER_EDIT: Edit = Edit {
    label: "launcher variables",
    anchor: LAUNCHER_ANCHOR,
    anchor_name: "the line that sets the bottle's variables",
    side: Side::After,
    lines: block!(
        "Menu Helper(?: arm64)?",
        "        # Cuvee: Metal reads its MTL_ variables as the app starts; passed here, the HUD's open its shader cache",
        "        # Cuvee: before Cuvee's library can raise its limit. The game still gets them, and the library starts the HUD then.",
        "        @names = grep { !/^MTL_HUD_/ } @names; # Cuvee";
        "                # Cuvee: open passes its own environment on to the app too, so they leave it until open returns.",
        "                delete local @ENV{grep { /^MTL_HUD_/ } keys %ENV}; # Cuvee"
    ),
    earlier: &[BLOCK_0_3_0, BLOCK_0_4_0],
};

/// The block Cuvee 0.3.0 wrote, which knew only `Menu Helper`.
const BLOCK_0_3_0: &[&str] = block!("Menu Helper");

/// The block Cuvee 0.4.0 wrote, which passed the HUD's variables too.
const BLOCK_0_4_0: &[&str] = block!("Menu Helper(?: arm64)?");

/// The launcher script of one CrossOver install.
#[derive(Debug, Clone)]
pub(crate) struct Files {
    pub script: Script,
    /// The kinds of bottle the runner has Wine for. Each kind's launcher
    /// apps run their own helper, and the block knows both.
    pub kinds: Vec<Arch>,
}

impl Files {
    /// Every file written and every kept original, for the checks that
    /// they may be.
    pub(crate) fn paths(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        (
            vec![self.script.installed.clone()],
            vec![self.script.keep.clone()],
        )
    }
}

/// What the launcher holds of the patch.
pub(crate) fn status(files: &Files) -> Report {
    Report::new(vec![script::status(
        &files.script,
        script::EDITS,
        script::LAUNCHER_ENV_EDIT_INDEX,
    )])
}

/// What the patch reaches: every kind of bottle the runner has, as the
/// block knows each kind's helper.
pub(crate) fn reach(files: &Files, report: &Report) -> Reach {
    Reach::of(&report.summary, files.kinds.iter().copied(), None)
}

/// Adds the block, or takes it out by writing the kept original again with
/// every other edit the launcher holds. Nothing is written when the
/// launcher is no build the engine knows, when its kept original would be
/// lost, or when taking the block out has no original to write from.
pub(crate) fn set(files: &Files, on: bool, checker: &dyn Checker) -> Report {
    let now = script::status(
        &files.script,
        script::EDITS,
        script::LAUNCHER_ENV_EDIT_INDEX,
    );
    let refusal = match (&now.before, on) {
        (FileState::Unrecognised { reason }, _) => Some(format!(
            "{reason}. This build is not supported, so nothing was changed."
        )),
        (FileState::Missing, _) => Some(format!(
            "it was not found at {}, so nothing was changed.",
            now.path.display()
        )),
        (_, true) => script::keep_refusal(
            &files.script,
            script::EDITS,
            script::LAUNCHER_ENV_EDIT_INDEX,
        )
        .map(|reason| format!("{reason} Nothing was changed.")),
        (FileState::Patched | FileState::PatchedEarlierIdentity, false) => {
            script::restorable(&files.script, script::EDITS)
                .err()
                .map(|reason| format!("{reason} Nothing was changed."))
        }
        (_, false) => None,
    };
    if let Some(reason) = refusal {
        return Report::new(vec![FileReport {
            outcome: Outcome::Refused { reason },
            ..now
        }]);
    }
    Report::new(vec![script::set(
        &files.script,
        script::EDITS,
        script::LAUNCHER_ENV_EDIT_INDEX,
        on,
        checker,
    )])
}

/// Made-up launchers of the shape the engine reads, for tests and the
/// sample disk.
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test support: a panic is the test's failure"
)]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "some parts serve only core's own tests")
)]
pub(crate) mod testing {
    use std::path::Path;

    use crate::fsx::fs;

    /// A launcher with the lines both of its patches go beside.
    pub(crate) const LAUNCHER: &str = "#!/usr/bin/perl\nsub setup_wine_environment()\n{\n    CXBottle::set_environment($cxconfig, \"Bottle environment variables\");\n}\nmy $cmd = \"wine\";\nexec $cmd, @wine_args, @args\n";

    /// Writes [`LAUNCHER`] into the bundle at `app`.
    pub(crate) fn put_launcher(app: &Path) {
        let launcher = app
            .join(crate::crossover::SHARED_SUPPORT_DIR)
            .join(crate::crossover::LAUNCHER_FILE);
        fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        fs::write(launcher, LAUNCHER).unwrap();
    }
}

#[cfg(test)]
mod tests;
