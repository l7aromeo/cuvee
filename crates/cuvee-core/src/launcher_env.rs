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
//! --env`) and exits; the new instance runs `bin/wine` again, which then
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
//!    `Menu Helper`, the one 0.4.0 wrote, or the one development builds
//!    after it wrote, which held the HUD's variables back, reads as patched
//!    by an earlier version: turning the patch on writes the current block,
//!    and turning it off puts the original back.
//! 6. Metal's own variables are passed like any other: Metal reads them
//!    once, as the launcher app first lists the GPUs, so they must be there
//!    at start. With the HUD's or frame capture's, Metal opens the app's
//!    shader cache then, before Cuvee's library can raise its limit.
//! 7. So when the settings beside the helper's own Wine raise that limit,
//!    read as the library reads them, the reopen sets Metal's folder for
//!    the app aside and names it to the app ([`cuvee_cpu::held_cache`]);
//!    missing or unreadable settings, an unknown cache folder or bundle
//!    identifier, or anything but Metal's folder or nothing in its place
//!    set nothing aside. A folder set aside already, or by another start
//!    of the app while this one sets it aside, stays so and is named
//!    again. The empty file is made only where nothing is, so a link that
//!    appears there is never written through. When `open` fails, the
//!    block puts the folder back itself.
//! 8. Turning this patch or the shader one off puts back every folder left
//!    aside ([`put_back_held`]).

use std::path::{Path, PathBuf};

use cuvee_cpu::held_cache::{self, Step};

use crate::fsx::fs;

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
/// that narrow which of the bottle's variables it compares and passes,
/// `$opening` the lines run right before `open`, `$failed` those run when
/// it fails, and `$subs` further subroutines. Every version's block is this
/// one with its own lines in those places, so they differ in those alone.
macro_rules! block {
    (
        $helper:literal,
        [$($names:literal),* $(,)?],
        [$($opening:literal),* $(,)?],
        [$($failed:literal),* $(,)?],
        [$($subs:literal),* $(,)?] $(,)?
    ) => {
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
            $($opening,)*
            concat!(
                "                exit 0 if system($cuvee::open, \"-n\", @set, \"--env\", \"",
                marker!(),
                "=1\", $app) == 0; # Cuvee"
            ),
            $($failed,)*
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
            $($subs,)*
        ]
    };
}

/// The block `bin/wine` gets. Every line carries `# Cuvee` or starts with
/// it, so none is a line of the vendor's.
///
/// `$cuvee::open`, `$cuvee::read_process` and `$cuvee::caches` are what the
/// block runs: the shipped block sets them to `/usr/bin/open`, its own
/// reader and its own `getconf`, and the tests set them first to fakes. The
/// reader uses `sysctl(2)` through Perl's `syscall`, which reads the
/// environment a process started with exactly; `ps -E` escapes some values
/// and can be fooled by others.
///
/// The helper is `Menu Helper`, or `Menu Helper arm64` in an Arm bottle's
/// launcher app, which holds no other.
///
/// Every variable is passed, Metal's own included: Metal reads them once,
/// as the app first lists the GPUs, so they must be there at start. With
/// the HUD's or frame capture's, Metal then opens the app's shader cache
/// before Cuvee's library loads, with its own limit. So when the library's
/// settings for the helper's Wine raise that limit, the block sets the
/// cache's folder aside first ([`cuvee_cpu::held_cache`]): it renames
/// Metal's folder in the user's cache folder, under the app's bundle
/// identifier, and leaves an empty file in its place, or makes an empty
/// folder to keep when there is none yet. It names the folder to the app,
/// and the library puts it back. When `open` fails, the block puts it back
/// itself. A folder set aside already, or by another start meanwhile,
/// stays so and is named again, and anything else in its place is left as
/// it is.
pub(crate) const LAUNCHER_EDIT: Edit = Edit {
    label: "launcher variables",
    anchor: LAUNCHER_ANCHOR,
    anchor_name: "the line that sets the bottle's variables",
    side: Side::After,
    lines: block!(
        "Menu Helper(?: arm64)?",
        [],
        [
            "                # Cuvee: with the HUD or frame capture on, Metal opens the app's shader cache as it starts, before Cuvee's",
            "                # Cuvee: library can raise its limit. With that limit on, the cache's folder is set aside until the library",
            "                # Cuvee: puts it back. The launcher and shader switches are separate, so the library's settings are read here.",
            "                $cuvee::caches //= \\&cuvee::caches; # Cuvee",
            "                my $held = cuvee::hold_metal($app, $path =~ / arm64$/ ? \"aarch64\" : \"x86_64\"); # Cuvee",
            "                push @set, \"--env\", \"CUVEE_METAL_HELD=$held\" if defined $held; # Cuvee",
        ],
        ["                cuvee::give_back($held) if defined $held; # Cuvee",],
        [
            "    sub cuvee::hold_metal { # Cuvee",
            "        my ($app, $arch) = @_; # Cuvee",
            "        return unless defined $ENV{CX_ROOT} and cuvee::shader_cache_on(\"$ENV{CX_ROOT}/lib/wine/$arch-unix/cuvee.conf\"); # Cuvee",
            "        my $caches = $cuvee::caches->(); # Cuvee",
            "        my $id = cuvee::bundle_id($app); # Cuvee",
            "        return unless defined $caches and defined $id; # Cuvee",
            "        my $place = \"$caches/$id/com.apple.metal\"; # Cuvee",
            "        my ($at, $was) = (cuvee::kind($place), cuvee::kind(\"$place.cuvee\")); # Cuvee",
            "        # Cuvee: one set aside already, by another start of the app or one whose library never loaded, stays so.",
            "        return $place if $was eq \"folder\" and $at eq \"empty\"; # Cuvee",
            "        if ($was eq \"missing\" and $at eq \"folder\") { # Cuvee",
            "            rename($place, \"$place.cuvee\") or return; # Cuvee",
            "        } elsif ($was eq \"missing\" and $at eq \"missing\") { # Cuvee",
            "            mkdir(\"$caches/$id\"); # Cuvee",
            "            mkdir(\"$place.cuvee\") or return; # Cuvee",
            "        } elsif ($was ne \"folder\" or $at ne \"missing\") { # Cuvee",
            "            return; # Cuvee",
            "        } # Cuvee",
            "        require Fcntl; # Cuvee",
            "        if (sysopen(my $stand_in, $place, Fcntl::O_WRONLY() | Fcntl::O_CREAT() | Fcntl::O_EXCL())) { # Cuvee",
            "            return $place; # Cuvee",
            "        } # Cuvee",
            "        # Cuvee: a stand-in made meanwhile by another start of the app keeps the folder aside for both.",
            "        return $place if cuvee::kind($place) eq \"empty\"; # Cuvee",
            "        cuvee::give_back($place); # Cuvee",
            "        return; # Cuvee",
            "    } # Cuvee",
            "    sub cuvee::give_back { # Cuvee",
            "        my ($place) = @_; # Cuvee",
            "        return unless cuvee::kind(\"$place.cuvee\") eq \"folder\"; # Cuvee",
            "        my $at = cuvee::kind($place); # Cuvee",
            "        unlink($place) if $at eq \"empty\"; # Cuvee",
            "        rename(\"$place.cuvee\", $place) if $at eq \"empty\" or $at eq \"missing\"; # Cuvee",
            "    } # Cuvee",
            "    sub cuvee::kind { # Cuvee",
            "        my ($path) = @_; # Cuvee",
            "        return \"missing\" unless lstat($path); # Cuvee",
            "        return -d _ ? \"folder\" : -f _ && -z _ ? \"empty\" : \"other\"; # Cuvee",
            "    } # Cuvee",
            "    sub cuvee::shader_cache_on { # Cuvee",
            "        my ($file) = @_; # Cuvee",
            "        open(my $conf, \"<\", $file) or return 0; # Cuvee",
            "        my @mib = map { /^shader_cache_mib=(.*)$/ ? $1 : () } <$conf>; # Cuvee",
            "        close($conf); # Cuvee",
            "        # Cuvee: as the library reads it: one line, in whole MiB, above Metal's own 1024 and at most 51200.",
            "        return @mib == 1 && $mib[0] =~ /^[0-9]+\\z/ && $mib[0] > 1024 && $mib[0] <= 51200; # Cuvee",
            "    } # Cuvee",
            "    sub cuvee::bundle_id { # Cuvee",
            "        my ($app) = @_; # Cuvee",
            "        open(my $plist, \"<\", \"$app/Contents/Info.plist\") or return; # Cuvee",
            "        my $text = do { local $/; <$plist> }; # Cuvee",
            "        close($plist); # Cuvee",
            "        return unless defined $text and $text =~ m%<key>CFBundleIdentifier</key>\\s*<string>([A-Za-z0-9][A-Za-z0-9.-]*)</string>%; # Cuvee",
            "        return $1; # Cuvee",
            "    } # Cuvee",
            "    sub cuvee::caches { # Cuvee",
            "        open(my $pipe, \"-|\", \"/usr/bin/getconf\", \"DARWIN_USER_CACHE_DIR\") or return; # Cuvee",
            "        my $dir = <$pipe>; # Cuvee",
            "        close($pipe) or return; # Cuvee",
            "        return unless defined $dir and $dir =~ m%^(/.*[^/\\n])/*\\n?\\z%; # Cuvee",
            "        return $1; # Cuvee",
            "    } # Cuvee",
        ],
    ),
    earlier: &[BLOCK_0_3_0, BLOCK_0_4_0, BLOCK_HUD_HELD_BACK],
};

/// The block Cuvee 0.3.0 wrote, which knew only `Menu Helper`.
const BLOCK_0_3_0: &[&str] = block!("Menu Helper", [], [], [], []);

/// The block Cuvee 0.4.0 wrote, which passed the HUD's variables too.
const BLOCK_0_4_0: &[&str] = block!("Menu Helper(?: arm64)?", [], [], [], []);

/// The block development builds after 0.4.0 wrote, which held the HUD's
/// variables back for the library to start the HUD later.
const BLOCK_HUD_HELD_BACK: &[&str] = block!(
    "Menu Helper(?: arm64)?",
    [
        "        # Cuvee: Metal reads its MTL_ variables as the app starts; passed here, the HUD's open its shader cache",
        "        # Cuvee: before Cuvee's library can raise its limit. The game still gets them, and the library starts the HUD then.",
        "        @names = grep { !/^MTL_HUD_/ } @names; # Cuvee"
    ],
    [
        "                # Cuvee: open passes its own environment on to the app too, so they leave it until open returns.",
        "                delete local @ENV{grep { /^MTL_HUD_/ } keys %ENV}; # Cuvee"
    ],
    [],
    [],
);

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
        (state @ (FileState::Unrecognised { .. } | FileState::AnotherVersion { .. }), _) => {
            script::unread_refusal(state)
        }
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

/// Puts back every Metal folder the block set aside in `caches`, the user's
/// cache folder, that no library put back: when a launcher app did not
/// start, or Wine never loaded the library. Run when a switch the block
/// needs is turned off, while no Wine runs, so none is put back early.
/// Returns how many went back.
pub(crate) fn put_back_held(caches: &Path) -> usize {
    let Ok(apps) = fs::read_dir(caches) else {
        return 0;
    };
    apps.flatten()
        .filter(|app| put_back(&app.path().join(held_cache::FOLDER)))
        .count()
}

/// Puts the folder kept for `place` back, as [`held_cache::step`] says.
fn put_back(place: &Path) -> bool {
    let kept = place.with_file_name(held_cache::KEPT);
    match held_cache::step(held_cache::kind(place), held_cache::kind(&kept)) {
        Ok(Step::Swap) => fs::remove_file(place).is_ok() && fs::rename(&kept, place).is_ok(),
        Ok(Step::Rename) => fs::rename(&kept, place).is_ok(),
        Err(_) => false,
    }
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
