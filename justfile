# The authority on how this project is built, tested and run.

generated := "app/Generated"
swift_bindings := "app/Sources/CuveeBackend/Generated"

# Lists the recipes.
default:
    @just --list

# Builds the Rust workspace.
build:
    cargo build --workspace

# Runs the Rust tests with cargo-nextest, each test in its own process, under
# the profile NEXTEST_PROFILE names (.config/nextest.toml). Nextest does not
# run doc tests, so cargo runs those after it.
test:
    cargo nextest run --workspace
    cargo test --workspace --doc

# Formats the Rust and the Swift code in place.
fmt:
    cargo fmt --all
    just _swift-format format --in-place

# Formatting, lints, doc comments rustdoc can read (a broken link or stray
# HTML in one is an error), and dependencies no code uses. Clippy also
# reports unused code: `unreachable_pub` (Cargo.toml) keeps an item no other
# crate reaches `pub(crate)`, where `dead_code` sees it. Periphery does the
# same for the Swift. The workspace's clippy builds cuvee-core with
# test-support, which cuvee-ffi's tests turn on, so clippy runs again on the
# two libraries the app links, as a release builds them: code only a test
# seam uses is unused there.
lint:
    cargo fmt --all --check
    just _swift-format lint --strict
    just _periphery
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy -p cuvee-core -p cuvee-ffi --lib -- -D warnings
    cargo clippy -p cuvee-cpu-shim --target {{cpu_dylib_target}} --all-targets -- -D warnings
    RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps --document-private-items
    cargo machete

# Runs the selected Xcode's swift-format, held to .swift-format, over every
# Swift file git tracks or would track. The bindings `just ffi` writes are
# ignored by git, so UniFFI's layout is left alone. The version comes first
# because releases lay code out differently, and CI's Xcode may not be yours.
_swift-format +args:
    xcrun swift-format --version
    git ls-files -z --cached --others --exclude-standard '*.swift' | xargs -0 xcrun swift-format {{args}}

# Reports Swift declarations nothing uses, held to app/.periphery.yml, and
# fails on any. It builds the package and its tests to index them, so the
# engine's bindings are written first. The version comes first, as with
# swift-format: CI pins one (ci.yml).
_periphery: ffi
    periphery version
    cd app && periphery scan

# Everything a pull request must pass; CI runs exactly this.
check: check-workflow-tools lint test app-test check-changelog check-cpu-dylib check-d3dmetal-library

# The action that installs the tools `just check` needs beyond the runner
# image, which CI's Check job and the release job both use.
check_tools_action := "./.github/actions/check-tools"

# Fails unless CI's Check job installs its tools through check_tools_action
# alone and the release job uses it too. Nothing runs the release workflow
# before a tag, so a tool only the Check job installs would first be missed
# by a release.
check-workflow-tools:
    #!/usr/bin/env bash
    set -euo pipefail
    # CI's Check job: its lines up to the next job's key.
    check_job="$(awk '/^  check:$/ { on = 1; next } on && /^  [a-z][a-z-]*:$/ { exit } on' .github/workflows/ci.yml)"
    if [ -z "$check_job" ]; then echo "ci.yml has no job named check" >&2; exit 1; fi
    problems=0
    if ! grep -qF "uses: {{check_tools_action}}" <<< "$check_job"; then
        echo "ci.yml's Check job does not use {{check_tools_action}}" >&2
        problems=1
    fi
    if grep -qE 'taiki-e/install-action|periphery\.zip' <<< "$check_job"; then
        echo "ci.yml's Check job installs tools of its own: install them in {{check_tools_action}}, which the release uses too" >&2
        problems=1
    fi
    if ! grep -qF "uses: {{check_tools_action}}" .github/workflows/release.yml; then
        echo "release.yml does not use {{check_tools_action}}, so it may lack a tool just check needs" >&2
        problems=1
    fi
    if [ "$problems" != 0 ]; then exit 1; fi
    echo "CI's Check job and the release job install the same tools"

# Refuses a changelog fragment the changelog could not take as it is.
check-changelog:
    cargo run -q -p xtask -- changelog check

# Moves the fragments in changelog.d into CHANGELOG.md as this version's
# section, when a release is prepared. Set the version in Cargo.toml first.
[doc("Moves the changelog fragments into CHANGELOG.md as a version's section.")]
changelog-assemble version:
    cargo run -q -p xtask -- changelog assemble {{version}} "$(date +%F)"

# Prints what the changelog says about a version; the release notes.
changelog-notes version:
    cargo run -q -p xtask -- changelog notes {{version}}

# Builds a scenario's made-up disk, the runners and bottles sample mode's
# engine reads, in $TMPDIR/cuvee-tests/sample/<scenario>, replacing the one
# built before. Nothing outside that folder is written. The disks are
# shared by every checkout on the Mac, so a build that finds another under
# way, from this checkout or another, waits for it to end, saying so.
[doc("Builds a scenario's made-up disk for sample mode.")]
sample-disk scenario:
    cargo run -q -p xtask -- sample-disk {{scenario}}

# Builds every scenario's disk, as `sample-disk` does each, for the tests
# that run the app or its model on them.
[doc("Builds every scenario's made-up disk for sample mode.")]
sample-disks:
    cargo run -q -p xtask -- sample-disks

# Rewrites THIRD_PARTY_NOTICES.txt from what the app links and what the
# programs `just cpu-dylib` and `just gst-plugin` build hold. Run after any
# change to Cargo.lock, the app's Swift packages or tools/gst-plugin/sources.txt.
# Needs cargo-about.
[doc("Rewrites THIRD_PARTY_NOTICES.txt from what the app links and carries.")]
notices: (_notices "THIRD_PARTY_NOTICES.txt")

# The Swift packages the app links, as SwiftPM pins them.
app_resolved := "app/Package.resolved"

# One licence file per pinned Swift package, named after its identity in
# app_resolved. Its first line is "<name> <version>": the version the licence
# was taken from, which must be the pinned one.
app_licenses := "tools/release/licenses"

# Fails when THIRD_PARTY_NOTICES.txt no longer matches Cargo.lock, the app's
# Swift packages and the plugin's pins.
check-notices:
    #!/usr/bin/env bash
    set -euo pipefail
    fresh="$(mktemp)"
    trap 'rm -f "$fresh"' EXIT
    just _notices "$fresh"
    diff "$fresh" THIRD_PARTY_NOTICES.txt || { echo "THIRD_PARTY_NOTICES.txt is out of date: run \`just notices\`" >&2; exit 1; }

# Some crates ship their licence text with Windows line endings. They are
# dropped, so the file is the same bytes whatever git does to line endings on
# the machine that commits it or checks it out.
#
# Each pinned Swift package's licence file follows the crates', whole: it
# names the package, its version and where the licence came from. A pin
# without a licence file, a licence from another version, or a file for a
# package no longer pinned fails.
_notices output:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo about generate --locked --fail -c about.toml -m crates/cuvee-ffi/Cargo.toml about.hbs | tr -d '\r' > "{{output}}"
    pinned=""
    if [ -f "{{app_resolved}}" ]; then
        count="$(plutil -extract pins raw -o - "{{app_resolved}}")"
        for ((i = 0; i < count; i++)); do
            identity="$(plutil -extract "pins.$i.identity" raw -o - "{{app_resolved}}")"
            version="$(plutil -extract "pins.$i.state.version" raw -o - "{{app_resolved}}")"
            licence="{{app_licenses}}/$identity.txt"
            if [ ! -f "$licence" ]; then
                echo "{{app_resolved}} pins $identity $version, which has no licence file: add $licence" >&2
                exit 1
            fi
            # The first line names the package and the version its licence was taken from.
            first="$(head -n 1 "$licence")"
            if [ "${first##* }" != "$version" ]; then
                echo "$licence is for \"$first\", but {{app_resolved}} pins $identity $version: take the licence from that version" >&2
                exit 1
            fi
            pinned="$pinned $identity.txt"
        done
    fi
    for licence in "{{app_licenses}}"/*.txt; do
        if [ ! -e "$licence" ]; then continue; fi
        case " $pinned " in
            *" ${licence##*/} "*) ;;
            *) echo "$licence is for a package {{app_resolved}} does not pin: remove it" >&2; exit 1 ;;
        esac
        {
            printf '\n-------------------------------------------------------------------------------\n'
            tr -d '\r' < "$licence"
            printf '\n'
        } >> "{{output}}"
    done
    # What `just cpu-dylib` builds, apart from the engine, ships in the app
    # too, and its own sections come last.
    cargo about generate --locked --fail -c about.toml -m crates/cuvee-cpu-shim/Cargo.toml about-cpu-dylib.hbs | tr -d '\r' >> "{{output}}"
    # And those of the library that is not built here, as they come with it.
    cat "{{d3dmetal_library}}/THIRD_PARTY_NOTICES.txt" >> "{{output}}"
    # Then the GStreamer plugin's, with the versions it is built from and the
    # LGPL's text.
    version() { sed -nE "s/^$1-([0-9.]+)\.tar\.xz .*/\1/p" tools/gst-plugin/sources.txt; }
    sed -e "s/@GST_LIBAV@/$(version gst-libav)/" -e "s/@FFMPEG@/$(version ffmpeg)/" \
        -e "s/@GLIB@/$(version glib)/" -e "s/@GSTREAMER@/$(version gstreamer)/" \
        tools/gst-plugin/notice.txt >> "{{output}}"
    cat tools/gst-plugin/LGPL-2.1.txt >> "{{output}}"

# How many mutants `just mutants` tests at a time: CARGO_MUTANTS_JOBS when it
# is set, else 4. cargo-mutants takes `-j`/`--jobs` over the variable, so
# either overrides it. Its jobs share one jobserver capped at the core count,
# so more jobs do not crowd the CPU; each keeps its own copy of the tree and
# its build, about 9 GB here, which is what bounds the count.
mutants_jobs := env_var_or_default("CARGO_MUTANTS_JOBS", "4")

# Where `just mutants` has cargo-mutants put its `mutants.out` folder:
# CARGO_MUTANTS_OUTPUT when it is set, else here. cargo-mutants reads the
# same variable.
mutants_output := env_var_or_default("CARGO_MUTANTS_OUTPUT", ".")

# Mutation-tests the Rust code: changes it in small ways and reports each
# change no test notices. Arguments go to cargo-mutants, such as
# `just mutants --in-diff changes.diff`. Each mutant's tests run under
# nextest's `mutants` profile, which stops at the first failure, and
# `mutants_jobs` mutants run at a time. `--in-place` mutates this tree
# itself, one mutant at a time, and cargo-mutants refuses a job count with
# it, so none is set then. Each argument reaches cargo-mutants as given, so
# a regex with spaces needs only the shell's quotes. Needs cargo-mutants and
# cargo-nextest.
#
# cargo-mutants counts a mutant as caught when nextest fails, and nextest
# also fails when it ends a test for its time. So `xtask mutants check` then
# reads each caught mutant's log and fails when it shows no failed test
# (.cargo/caught-by-time.toml says when one may). It reads only a
# `mutants.out` folder this run made: each run that tests a mutant makes a
# new one, and `--list` leaves the old one. It runs even when cargo-mutants
# failed, so one run reports missed mutants and these together. The recipe
# exits with cargo-mutants' code when that is not 0, since it tells what
# kind of failure came first (2 missed mutants, 3 timeouts, 4 a failing
# baseline), and with the check's otherwise. `-o` is refused, since the
# check would not see the folder it names.
[doc("Mutation-tests the Rust code and reports changes no test notices.")]
[positional-arguments]
mutants *args:
    #!/usr/bin/env bash
    set -uo pipefail
    {{ if args =~ '(^|\s)(-o|--output)' { error("set CARGO_MUTANTS_OUTPUT rather than passing -o, so the check reads the same folder") } else { "" } }}
    before=$(cargo run -q -p xtask -- mutants mark "{{mutants_output}}/mutants.out") || exit
    {{ if args =~ '(^|\s)--in-place(\s|$)' { "" } else { "CARGO_MUTANTS_JOBS=" + mutants_jobs } }} NEXTEST_PROFILE=mutants CARGO_MUTANTS_OUTPUT="{{mutants_output}}" cargo mutants "$@"
    mutated=$?
    cargo run -q -p xtask -- mutants check "{{mutants_output}}/mutants.out" --since "$before"
    checked=$?
    exit $(( mutated != 0 ? mutated : checked ))

# Mutation-tests the Swift model, CuveeKit, with Muter (app/muter.conf.yml).
# Name files under app/ to limit the run. Four mutants run at a time, each
# in its own clone of the package, as `mutationTestWorkers` in that file
# says. Coverage is skipped because Muter's coverage step fails on this
# package. Needs Muter 17 or later, from its Homebrew tap.
[doc("Mutation-tests CuveeKit with Muter; name files under app/ to limit it.")]
mutants-app *files: ffi sample-disks
    cd app && muter run --skip-coverage --skip-update-check {{ if files == "" { "" } else { "--files-to-mutate " + files } }}

# Rebuilds what the Swift package links against: the Rust static library, the
# UniFFI Swift bindings and the XCFramework wrapping both. Run after any change
# under crates/. `profile` is debug while developing and release for an app
# that ships, so the engine in it is optimised.
[doc("Rebuilds the Rust library and Swift bindings the app links against.")]
ffi profile="debug":
    just _build-ffi {{profile}}
    rm -rf {{generated}} {{swift_bindings}}
    mkdir -p {{generated}}/include {{swift_bindings}}
    cargo run -q -p uniffi-bindgen -- generate --library target/{{profile}}/libcuvee_ffi.dylib --language swift --out-dir {{generated}}/bindings
    mv {{generated}}/bindings/cuvee_ffi.swift {{swift_bindings}}/
    mv {{generated}}/bindings/cuvee_ffiFFI.h {{generated}}/include/
    mv {{generated}}/bindings/cuvee_ffiFFI.modulemap {{generated}}/include/module.modulemap
    rmdir {{generated}}/bindings
    xcodebuild -create-xcframework -library target/{{profile}}/libcuvee_ffi.a -headers {{generated}}/include -output {{generated}}/CuveeFFI.xcframework

# The target cuvee.dylib is built for: CrossOver's Wine runs x86_64 code
# under Rosetta, and the library loads into it.
cpu_dylib_target := "x86_64-apple-darwin"

# The target of the same library for CrossOver's arm64 Wine.
arm_dylib_target := "aarch64-apple-darwin"

# Where `just cpu-dylib` leaves what it builds, by the names the app carries.
cpu_dylib := "target/shim/cuvee.dylib"
arm_dylib := "target/shim/cuvee-arm64.dylib"
metal_check := "target/shim/cuvee-metal-check"

# Builds what the app carries for CrossOver's Wine:
# - cuvee.dylib, the library the engine installs beside the x86_64 ntdll.so,
#   which loads it by the name `@loader_path/cuvee.dylib`;
# - cuvee-arm64.dylib, which it installs beside the arm64 ntdll.so as `cv`,
#   loaded as `@loader_path/cv`: that ntdll.so has room for a short name only;
# - cuvee-metal-check, for both processors, which says whether Metal's shader
#   cache can be made larger on this Mac;
#
# cuvee-d3dmetal.dylib, which the engine installs beside either of the first
# two and Apple's libd3dshared opens in D3DMetal's place, is not built here:
# `just d3dmetal-library` fetches it into `sidecar`.
#
# The build fails when a library names itself otherwise, or, with a hint,
# when Rust lacks a target. The `shim` profile aborts on a panic, which must
# not unwind through Wine. They ship in the app, so the paths rustc writes
# are renamed as in `_build-ffi`.
[doc("Builds the libraries the engine installs into Wine, and the Metal check.")]
cpu-dylib: d3dmetal-library
    #!/usr/bin/env bash
    set -euo pipefail
    remap() { printf -- '--remap-path-prefix=%s=%s' "$1" "$2"; }
    flags="$(remap "${CARGO_HOME:-$HOME/.cargo}" /cargo)"$'\x1f'"$(remap "${RUSTUP_HOME:-$HOME/.rustup}" /rustup)"$'\x1f'"$(remap "{{justfile_directory()}}" /cuvee)"
    mkdir -p target/shim
    # Every processor's part of the library $1 must have a load command $2,
    # which names $3.
    names() {
        found="$(otool -arch all -l "$1" | awk -v command="$2" '$1 == "cmd" && $2 == command { getline; getline; print $2 }' | sort -u)"
        if [ "$found" != "$3" ]; then echo "$1 has $2 $found, not $3" >&2; exit 1; fi
        echo "$1 has $2 $found"
    }
    # The library built for target $1 goes to $2 and must name itself $3.
    build() {
        if [ ! -d "$(rustc --print sysroot)/lib/rustlib/$1" ]; then
            echo "$2 needs Rust's $1 target: rustup target add $1" >&2
            exit 1
        fi
        CARGO_ENCODED_RUSTFLAGS="$flags" cargo build -p cuvee-cpu-shim --profile shim --target "$1"
        cp "target/$1/shim/libcuvee_cpu_shim.dylib" "$2"
        names "$2" LC_ID_DYLIB "$3"
    }
    build {{cpu_dylib_target}} {{cpu_dylib}} @loader_path/cuvee.dylib
    build {{arm_dylib_target}} {{arm_dylib}} @loader_path/cv
    lipo -create -output {{metal_check}} \
        target/{{cpu_dylib_target}}/shim/cuvee-metal-check target/{{arm_dylib_target}}/shim/cuvee-metal-check

# Checks on the built libraries that each part runs only when cuvee.conf names
# it. Each library is loaded into cuvee-metal-check, beside a cuvee.conf of
# each kind. The program finds Metal's pointer (exit 0) unless the shader part
# has put its own function there (exit 1), and the CPU part says under
# CUVEE_TRACE that it ran. Where the program cannot find the pointer even
# without a library, or the Mac cannot run x86_64 code, what that leaves
# unchecked is said.
#
# The part that has D3DMetal opened through cuvee-d3dmetal.dylib is checked
# with stand-ins that have the names of Apple's two files and ask getenv
# (crates/cuvee-cpu-shim/check): what each is told, and that the program and
# its environment never see it.
#
# A launcher app's cache folder is checked in a made-up cache folder: with
# Metal's folder set aside and its place held by an empty file or nothing,
# the library puts it back whatever cuvee.conf says; anything else in its
# place, or no variable, leaves both as they are.
[doc("Checks that each part of the built libraries runs only when asked to.")]
check-cpu-dylib: cpu-dylib
    #!/usr/bin/env bash
    set -euo pipefail
    # The library is told its folder without symbolic links.
    folder="$(cd "$(mktemp -d)" && pwd -P)"
    trap 'rm -rf "$folder"' EXIT
    problems=0
    # Runs the check program as processor $1 with the library beside a
    # cuvee.conf that says $2, or none when it is "none". The program must
    # exit $3, and the CPU part must have run when $4 is "cpu".
    expect() {
        rm -f "$folder/cuvee.conf"
        if [ "$2" != none ]; then printf "$2" > "$folder/cuvee.conf"; fi
        status=0
        /usr/bin/arch "-$1" /usr/bin/env CUVEE_TRACE=1 DYLD_INSERT_LIBRARIES="$folder/library" \
            {{metal_check}} > "$folder/out" 2> "$folder/err" || status=$?
        ran=none
        if grep -q '^cuvee: features' "$folder/err"; then ran=cpu; fi
        if [ "$status" != "$3" ] || [ "$ran" != "$4" ]; then
            echo "$1, cuvee.conf $2: exit $status and CPU part $ran, not $3 and $4" >&2
            cat "$folder/out" "$folder/err" >&2
            problems=1
        else
            echo "$1, cuvee.conf $2: exit $status, CPU part $ran"
        fi
    }
    # Has the stand-ins $3 loaded as processor $1 with whatever is in the
    # folder, and the further arguments as variables. They must print $4; $2
    # says which case it is.
    asked() {
        processor=$1; case=$2; libraries=$3; wanted=$4; shift 4
        paths=()
        for library in $libraries; do paths+=("$folder/$library"); done
        told="$(/usr/bin/arch "-$processor" /usr/bin/env "$@" CUVEE_TRACE=1 DYLD_INSERT_LIBRARIES="$folder/library" \
            "$folder/ask" "${paths[@]}" 2> "$folder/err")" || told="exit $?"
        told="${told//"$folder"/.}"
        if [ "$told" != "$wanted" ]; then
            echo "$processor, D3DMetal, $case: $told, not $wanted" >&2
            cat "$folder/err" >&2
            problems=1
        else
            echo "$processor, D3DMetal, $case: $told"
        fi
    }
    # Runs the check program as processor $1 beside a cuvee.conf that says
    # $2, or none when it is "none", after making Metal's folder in a
    # made-up cache folder as $3 says: "kept" sets it aside, holding a file,
    # "kept-empty" sets it aside empty, "none" keeps nothing, and then the
    # place holds "stand-in", an empty file, "data", a file with data,
    # "folder", Metal's folder put back already by another start's library,
    # or "nothing". $4 is the variable, "held" or "none". The folders must
    # end as $5 says, and the library's trace say $6 when it is given.
    held() {
        rm -rf "$folder/cache" "$folder/cuvee.conf"
        if [ "$2" != none ]; then printf "$2" > "$folder/cuvee.conf"; fi
        place="$folder/cache/app.id/com.apple.metal"
        mkdir -p "$folder/cache/app.id"
        case "$3" in
            kept,*) mkdir "$place.cuvee"; echo shaders > "$place.cuvee/functions.data" ;;
            kept-empty,*) mkdir "$place.cuvee" ;;
        esac
        case "$3" in
            *,stand-in) : > "$place" ;;
            *,data) echo data > "$place" ;;
            *,folder) mkdir "$place"; echo shaders > "$place/functions.data" ;;
        esac
        variable=()
        if [ "$4" = held ]; then variable=("CUVEE_METAL_HELD=$place"); fi
        /usr/bin/arch "-$1" /usr/bin/env "${variable[@]}" CUVEE_TRACE=1 DYLD_INSERT_LIBRARIES="$folder/library" \
            {{metal_check}} > /dev/null 2> "$folder/err" || true
        got=""
        for path in "$place" "$place.cuvee"; do
            if [ -d "$path" ]; then got+="folder($(ls "$path" | tr '\n' ' '))"
            elif [ -s "$path" ]; then got+="data"
            elif [ -f "$path" ]; then got+="empty"
            else got+="none"; fi
            got+=" "
        done
        if [ "$got" != "$5 " ] || { [ -n "${6:-}" ] && ! grep -qF "$6" "$folder/err"; }; then
            echo "$1, cache folder, cuvee.conf $2, $3, variable $4: $got, not $5" >&2
            cat "$folder/err" >&2
            problems=1
        else
            echo "$1, cache folder, cuvee.conf $2, $3, variable $4: $got"
        fi
    }
    both=(-arch x86_64 -arch arm64 -Wall -Werror)
    stand_in() { clang "${both[@]}" -dynamiclib crates/cuvee-cpu-shim/check/asker.c -install_name "$2" -o "$folder/$1" "${@:3}"; }
    clang "${both[@]}" crates/cuvee-cpu-shim/check/ask.c -o "$folder/ask"
    stand_in shared @rpath/libd3dshared.dylib
    # As in Apple's D3DMetal, the pointers share their page with its data.
    stand_in d3dmetal /System/Library/Frameworks/D3DMetal.framework/Versions/A/D3DMetal -Wl,-no_data_const
    stand_in other @rpath/other.dylib
    front="$folder/cuvee-d3dmetal.dylib"
    digest="$(shasum -a 256 {{d3dmetal_dylib}} | cut -d ' ' -f 1)"
    for processor in x86_64 arm64; do
        if ! /usr/bin/arch "-$processor" /usr/bin/true 2> /dev/null; then
            echo "$processor: skipped, this Mac cannot run it"
            continue
        fi
        # What the program exits with while the shader part is off.
        off=0
        reason="$(/usr/bin/arch "-$processor" {{metal_check}})" || off=$?
        if [ "$off" != 0 ]; then echo "$processor: the shader part is not checked, as it cannot work here: $reason"; fi
        # The arm64 library has no CPU part to turn on.
        if [ "$processor" = x86_64 ]; then library={{cpu_dylib}}; cpu=cpu; else library={{arm_dylib}}; cpu=none; fi
        cp "$library" "$folder/library"
        expect "$processor" none "$off" none
        expect "$processor" 'another=on\n' "$off" none
        expect "$processor" 'shader_cache_mib=1024\n' "$off" none
        expect "$processor" 'shader_cache_mib=10240\n' 1 none
        expect "$processor" 'cpu_features=on\n' "$off" "$cpu"
        expect "$processor" 'cpu_features=on\nshader_cache_mib=10240\n' 1 "$cpu"
        nobody="shared:-,- d3dmetal:-,- other:-,- program:-,- environ:0"
        cp {{d3dmetal_dylib}} "$front"
        rm "$folder/cuvee.conf"
        asked "$processor" "no cuvee.conf" "shared d3dmetal other" "$nobody"
        echo "d3dmetal=$digest" > "$folder/cuvee.conf"
        asked "$processor" on "shared d3dmetal other" \
            "shared:./cuvee-d3dmetal.dylib,- d3dmetal:-,0 other:-,- program:-,- environ:0"
        asked "$processor" "D3DMetal opened by something else" "d3dmetal shared" \
            "d3dmetal:-,- shared:./cuvee-d3dmetal.dylib,- program:-,- environ:0"
        asked "$processor" "the user's own path" "shared d3dmetal other" \
            "shared:mine,- d3dmetal:mine,- other:mine,- program:mine,- environ:1" D3DMETAL_FRAMEWORK_PATH=mine
        asked "$processor" "the user's own overlap" "shared d3dmetal other" \
            "shared:./cuvee-d3dmetal.dylib,1 d3dmetal:-,1 other:-,1 program:-,1 environ:1" MPL_ALLOW_ENCODERS_OVERLAP=1
        printf changed >> "$front"
        asked "$processor" "a changed library" "shared d3dmetal other" "$nobody"
        rm "$front"
        asked "$processor" "no library" "shared d3dmetal other" "$nobody"
        on='shader_cache_mib=10240\n'
        held "$processor" "$on" kept,stand-in held "folder(functions.data ) none"
        held "$processor" "$on" kept-empty,nothing held "folder() none"
        held "$processor" none kept,stand-in held "folder(functions.data ) none"
        held "$processor" "$on" kept,data held "data folder(functions.data )"
        held "$processor" "$on" kept,stand-in none "empty folder(functions.data )"
        held "$processor" "$on" none,stand-in held "empty none"
        held "$processor" "$on" none,folder held "folder(functions.data ) none" \
            "cuvee: Metal's cache folder left: no folder was kept beside it"
    done
    exit "$problems"

# Checks what a game gets from the finished library in front of D3DMetal. It
# comes to the library as a game does: Cuvee's own library is loaded into it,
# and a stand-in for Apple's libd3dshared opens D3DMetal, or the library in
# front of it. The small game (crates/cuvee-cpu-shim/check) then makes a
# device, presents a frame, and asks whether it may use opacity micromaps and
# how many frames it may have. It must get through within a time limit, and
# get what cuvee.conf turns on and nothing else.
#
# The library works only beside a Cuvee its author released
# (sidecar/cuvee-d3dmetal/README.md). This looks for one in the Applications
# folder of all users and installs none. Without one, every part has to stay
# off; with `awake`, for CI, which puts one there first, that is a failure.
# Frame generation needs Metal 4: on a Mac without it, it has to stay off.
#
# Each start has a home folder of its own, so nothing is written to yours. When
# the game gets something else, what the library wrote is printed; its numbers
# are for its author.
[doc("Checks what a game gets from the library in front of D3DMetal.")]
check-d3dmetal-library state="either": cpu-dylib
    #!/usr/bin/env bash
    set -euo pipefail
    case "{{state}}" in
        either | awake) ;;
        *) echo "check-d3dmetal-library takes awake or nothing, not {{state}}" >&2; exit 1 ;;
    esac
    # A start takes a second or two, the first on a busy Mac some more.
    seconds=60
    folder="$(cd "$(mktemp -d)" && pwd -P)"
    trap 'rm -rf "$folder"' EXIT
    sources=crates/cuvee-cpu-shim/check
    both=(-arch x86_64 -arch arm64 -Wall -Werror)
    mkdir "$folder/D3DMetal.framework"
    clang++ "${both[@]}" -std=c++17 -dynamiclib "$sources/d3dmetal.cpp" \
        -install_name @rpath/D3DMetal.framework/D3DMetal -o "$folder/D3DMetal.framework/D3DMetal"
    clang "${both[@]}" -dynamiclib "$sources/shared.c" \
        -install_name @rpath/libd3dshared.dylib -rpath @loader_path -o "$folder/shared"
    clang++ "${both[@]}" -std=c++17 -fobjc-arc "$sources/game.mm" \
        -framework Foundation -framework Metal -framework QuartzCore -o "$folder/game"
    cp {{d3dmetal_dylib}} "$folder/cuvee-d3dmetal.dylib"
    digest="$(shasum -a 256 {{d3dmetal_dylib}} | cut -d ' ' -f 1)"
    # A release is signed with Cuvee's own certificate; other builds are not.
    if codesign --verify --ignore-resources -R='certificate leaf = H"{{signing_certificate_sha1}}"' \
        /Applications/Cuvee.app 2> /dev/null; then
        awake=yes
        echo "A released Cuvee is in /Applications: each part has to be on by its line of cuvee.conf."
    elif [ "{{state}}" = awake ]; then
        echo "no released Cuvee is in /Applications, so the library sleeps" >&2
        exit 1
    else
        awake=no
        echo "No released Cuvee is in /Applications: every part has to stay off."
    fi
    problems=0
    # Starts the game as processor $1 beside a cuvee.conf with the lines $2, or
    # none when it is "none". It must say that it got $3.
    expect() {
        rm -rf "$folder/cuvee.conf" "$folder/home"
        mkdir "$folder/home"
        if [ "$2" != none ]; then printf "d3dmetal=$digest\n$2" > "$folder/cuvee.conf"; fi
        status=0
        said="$(/usr/bin/perl -e 'alarm shift; exec @ARGV' "$seconds" /usr/bin/arch "-$1" /usr/bin/env \
            HOME="$folder/home" CUVEE_TRACE=1 DYLD_INSERT_LIBRARIES="$folder/library" \
            "$folder/game" "$folder/shared" 2> "$folder/err")" || status=$?
        gpu="$(head -n 1 <<< "$said")"
        got="$(tail -n +2 <<< "$said")"
        # 128 and SIGALRM: the next one would hang as well.
        if [ "$status" = 142 ]; then
            echo "$1, cuvee.conf ${2:-turns nothing on}: hung for $seconds seconds" >&2
            cat "$folder/err" >&2
            exit 1
        fi
        if [ "$status" != 0 ]; then got="exit $status"; fi
        if [ "$got" != "$3" ]; then
            echo "$1, cuvee.conf ${2:-turns nothing on}: $got, not $3" >&2
            cat "$folder/err" >&2
            problems=1
        else
            echo "$1, cuvee.conf ${2:-turns nothing on}: $got"
        fi
    }
    none="no opacity micromaps"
    for processor in x86_64 arm64; do
        if ! /usr/bin/arch "-$processor" /usr/bin/true 2> /dev/null; then
            echo "$processor: skipped, this Mac cannot run it"
            continue
        fi
        if [ "$processor" = x86_64 ]; then library={{cpu_dylib}}; else library={{arm_dylib}}; fi
        cp "$library" "$folder/library"
        # D3DMetal alone.
        expect "$processor" none "D3DMetal: $none, up to 2x"
        echo "$processor: $gpu"
        micromaps="$none"
        most=2x
        if [ "$awake" = yes ]; then
            micromaps="opacity micromaps"
            case "$gpu" in
                *", Metal 4") most=4x ;;
                *) echo "$processor: without Metal 4 frame generation has to stay off" ;;
            esac
        fi
        front=cuvee-d3dmetal.dylib
        expect "$processor" '' "$front: $none, up to 2x"
        expect "$processor" 'ray_tracing=on\n' "$front: $micromaps, up to 2x"
        expect "$processor" 'frame_generation=paced\n' "$front: $none, up to $most"
        expect "$processor" 'frame_generation=uncapped\n' "$front: $none, up to $most"
        expect "$processor" 'ray_tracing=on\nframe_generation=paced\n' "$front: $micromaps, up to $most"
        expect "$processor" 'ray_tracing=on\nframe_generation=uncapped\n' "$front: $micromaps, up to $most"
    done
    exit "$problems"

# The library in front of D3DMetal, the one part of Cuvee that is not open
# source (sidecar/cuvee-d3dmetal/README.md). The folder holds its terms, the
# notices of the code in it, and `built-from`: its version, the commit of its
# own repository and its SHA-256. The file itself is a release of Cuvee's
# repository. A build downloads it into the folder, where git ignores it.
d3dmetal_library := "sidecar/cuvee-d3dmetal"
d3dmetal_dylib := d3dmetal_library + "/cuvee-d3dmetal.dylib"
d3dmetal_releases := "https://github.com/" + repository + "/releases/download"

# Downloads that library where it is not in its folder yet, or another version
# is. Fails unless it is the file `built-from` pins, and what the engine counts
# on: a part for each processor that names itself as the file beside the one
# that loads it, passes on every name of D3DMetal's, and names no folder of the
# Mac that built it.
[doc("Fetches the finished library in front of D3DMetal and checks it.")]
d3dmetal-library:
    #!/usr/bin/env bash
    set -euo pipefail
    pinned() { awk -v name="$1" '$1 == name { print $2 }' "{{d3dmetal_library}}/built-from"; }
    version="$(pinned version)"
    sha256="$(pinned sha256)"
    # A version still being worked on is a pre-release, as 0.5.0-beta.1.
    if ! [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z]+(\.[0-9A-Za-z]+)*)?$ && "$sha256" =~ ^[0-9a-f]{64}$ ]]; then
        echo "{{d3dmetal_library}}/built-from pins no version or no SHA-256" >&2
        exit 1
    fi
    fail() { echo "cuvee-d3dmetal.dylib $version $1" >&2; exit 1; }
    is_pinned() { echo "$sha256  $1" | shasum -a 256 -c --status - 2> /dev/null; }
    library="{{d3dmetal_dylib}}"
    if ! is_pinned "$library"; then
        address="{{d3dmetal_releases}}/d3dmetal-shim-$version/cuvee-d3dmetal.dylib"
        # Told by the file: macOS's curl can return 0 when its last retry failed.
        curl -fsSL --retry 3 -o "$library.part" "$address" || true
        if [ ! -f "$library.part" ]; then fail "cannot be downloaded from $address"; fi
        if ! is_pinned "$library.part"; then
            rm -f "$library.part"
            fail "from $address does not have the SHA-256 {{d3dmetal_library}}/built-from pins"
        fi
        mv "$library.part" "$library"
    fi
    if [ "$(lipo -archs "$library")" != "x86_64 arm64" ]; then fail "is for $(lipo -archs "$library"), not x86_64 arm64"; fi
    names() {
        named="$(otool -arch all -l "$library" | awk -v command="$1" '$1 == "cmd" && $2 == command { getline; getline; print $2 }' | sort | uniq -c | awk '{ print $1, $2 }')"
        if [ "$named" != "2 $2" ]; then fail "has $1 $named, not $2 for both"; fi
    }
    names LC_ID_DYLIB @loader_path/cuvee-d3dmetal.dylib
    names LC_REEXPORT_DYLIB @rpath/D3DMetal.framework/D3DMetal
    if grep -qaF /Users/ "$library"; then fail "names a folder in /Users"; fi
    echo "$library is version $version, as pinned"

# Takes a new build of that library from `folder`, where its own repository
# leaves it with its papers: the file goes in as if downloaded, and is pinned.
[doc("Pins a new build of the library in front of D3DMetal.")]
take-d3dmetal-library folder:
    #!/usr/bin/env bash
    set -euo pipefail
    sha256="$(awk '$1 == "sha256" { print $2 }' "{{folder}}/built-from")"
    if ! echo "$sha256  {{folder}}/cuvee-d3dmetal.dylib" | shasum -a 256 -c --status -; then
        echo "{{folder}}/cuvee-d3dmetal.dylib is not the file its built-from names" >&2
        exit 1
    fi
    cp "{{folder}}/cuvee-d3dmetal.dylib" "{{folder}}/THIRD_PARTY_NOTICES.txt" "{{folder}}/built-from" "{{d3dmetal_library}}/"
    cp "{{folder}}/LICENSE-LIBRARY" "{{d3dmetal_library}}/LICENSE"
    just d3dmetal-library notices

# Makes the pinned library public, as a release that builds download it from.
# For the maintainer, once a version, before the pull request that pins it: CI
# cannot build that one without it. A version still being worked on has a
# pre-release's number, as 0.5.0-beta.1, so that 0.5.0 stays free for the
# finished one. Its tag starts no release of Cuvee, and a
# pre-release is never the "latest", by which installed copies and the README
# find Cuvee.
[doc("Publishes the pinned library in front of D3DMetal for builds to download.")]
[confirm("This makes the library public on GitHub. Go on? (y/n)")]
publish-d3dmetal-library: d3dmetal-library
    #!/usr/bin/env bash
    set -euo pipefail
    version="$(awk '$1 == "version" { print $2 }' "{{d3dmetal_library}}/built-from")"
    gh release create "d3dmetal-shim-$version" --repo "{{repository}}" --prerelease --latest=false \
        --title "d3dmetal-shim $version" \
        --notes "The library Cuvee puts in front of D3DMetal, which building Cuvee downloads. This is not the app: that is the [latest release](https://github.com/{{repository}}/releases/latest)." \
        {{d3dmetal_dylib}} "{{d3dmetal_library}}/LICENSE" "{{d3dmetal_library}}/THIRD_PARTY_NOTICES.txt" "{{d3dmetal_library}}/built-from"

# Where `just gst-plugin` leaves the plugin, one file for both processors,
# and what checking it needs. Its work folder keeps the tarballs it is built
# from.
gst_plugin := "target/gst-plugin"
gst_plugin_work := "target/gst-plugin-build"

# Builds the GStreamer plugin the engine installs so that Wine can decode WMV
# video and WMA sound (tools/gst-plugin/README.md), and checks it. The
# tarballs it is built from are fetched once and held to the hashes in
# tools/gst-plugin/sources.txt; it is rebuilt only when its pins, patches or
# script change. Needs meson, ninja, pkgconf, nasm, gettext and pcre2 from Homebrew.
[doc("Builds and checks the WMV and WMA decoder plugin for Wine's GStreamer.")]
gst-plugin:
    tools/gst-plugin/build.sh "{{justfile_directory()}}/{{gst_plugin_work}}" "{{justfile_directory()}}/{{gst_plugin}}" {{macos_minimum}}

# Checks the plugin as `just gst-plugin` does after a build: it names no
# library but libSystem, binds every symbol at load from libSystem and the
# libraries winegstreamer.so loads, exports only its descriptor, and fits the
# size budget (tools/gst-plugin/check.sh).
[doc("Checks the built WMV and WMA decoder plugin.")]
check-gst-plugin: gst-plugin
    tools/gst-plugin/check.sh "{{gst_plugin}}" {{macos_minimum}}

# Puts in `folder` the source a release attaches for the plugin, as its
# licence asks: the tarballs it is built from, checked against their pins,
# and tools/gst-plugin with the patches and scripts that build it.
[doc("Collects the plugin's source and build scripts for a release.")]
gst-plugin-sources folder: gst-plugin
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p "{{folder}}"
    while read -r file sha256 address; do
        case "$file" in '' | '#'*) continue ;; esac
        cp "{{gst_plugin_work}}/downloads/$file" "{{folder}}/$file"
        echo "$sha256  {{folder}}/$file" | shasum -a 256 -c --status -
    done < tools/gst-plugin/sources.txt
    tar -czf "{{folder}}/cuvee-gst-plugin-build-$(just _version).tar.gz" -C tools gst-plugin
    ls -l "{{folder}}"

# Lists the commits on FFmpeg's release branch since the pinned release that
# touch a file the plugin is built from, each with those files, through
# GitHub's mirror of FFmpeg. Run before each release of Cuvee: any commit it
# lists is a reason to move the pin to the newest release of that branch,
# then `just notices`. Needs gh, signed in.
[doc("Lists FFmpeg fixes since the plugin's pin that touch what it is built from.")]
gst-plugin-advisories: gst-plugin
    #!/usr/bin/env bash
    set -euo pipefail
    version="$(sed -nE 's/^ffmpeg-([0-9.]+)\.tar\.xz .*/\1/p' tools/gst-plugin/sources.txt)"
    branch="release/${version%.*}"
    LC_ALL=C sort -u {{gst_plugin}}/ffmpeg-files-*.txt > "{{gst_plugin}}/ffmpeg-files.txt"
    found=0
    while read -r sha subject; do
        hits="$(gh api "repos/FFmpeg/FFmpeg/commits/$sha" --jq '.files[].filename' | LC_ALL=C sort -u \
            | LC_ALL=C comm -12 - "{{gst_plugin}}/ffmpeg-files.txt")"
        if [ -n "$hits" ]; then
            found=1
            echo "$sha $subject"
            echo "$hits" | sed 's/^/    /'
        fi
    done < <(gh api "repos/FFmpeg/FFmpeg/compare/n$version...$branch" --paginate \
        --jq '.commits[] | .sha + " " + (.commit.message | split("\n")[0])')
    if [ "$found" = 0 ]; then echo "No commit on $branch since n$version touches a file the plugin is built from."; fi

# Puts what `just gst-plugin` builds where the engine of a `swift build` app
# looks for it, as `_place-cpu-dylib` does for the libraries.
_place-gst-plugin configuration="debug": gst-plugin
    #!/usr/bin/env bash
    set -euo pipefail
    contents="$(swift build --package-path app -c {{configuration}} --show-bin-path)/.."
    mkdir -p "$contents/Frameworks"
    cp {{gst_plugin}}/libgstlibav.dylib "$contents/Frameworks/"

# Puts what `just cpu-dylib` builds where the engine of a `swift build` or
# `swift run` app looks for it: Frameworks and Helpers beside the folder
# holding the executable, as in an app's Contents. `configuration` is
# SwiftPM's debug or release.
_place-cpu-dylib configuration="debug": cpu-dylib
    #!/usr/bin/env bash
    set -euo pipefail
    contents="$(swift build --package-path app -c {{configuration}} --show-bin-path)/.."
    mkdir -p "$contents/Frameworks" "$contents/Helpers"
    cp {{cpu_dylib}} {{arm_dylib}} {{d3dmetal_dylib}} "$contents/Frameworks/"
    cp {{metal_check}} "$contents/Helpers/"

# Builds the engine library. A release build ships, so the paths rustc writes
# into it, such as panic locations, are renamed: the Cargo and rustup homes
# and this checkout become /cargo, /rustup and /cuvee, and the app names no
# builder's folder (`check-bundle-paths`). Cargo's trim-paths would do this
# but is not stable. Debug builds keep the real paths, and their cache.
_build-ffi profile:
    #!/usr/bin/env bash
    set -euo pipefail
    remap() { printf -- '--remap-path-prefix=%s=%s' "$1" "$2"; }
    case "{{profile}}" in
        debug) cargo build -p cuvee-ffi ;;
        release)
            # One flag per field, separated as CARGO_ENCODED_RUSTFLAGS takes
            # them, so a home folder with spaces stays one path.
            flags="$(remap "${CARGO_HOME:-$HOME/.cargo}" /cargo)"$'\x1f'"$(remap "${RUSTUP_HOME:-$HOME/.rustup}" /rustup)"$'\x1f'"$(remap "{{justfile_directory()}}" /cuvee)"
            CARGO_ENCODED_RUSTFLAGS="$flags" cargo build -p cuvee-ffi --release
            ;;
        *) echo "profile is debug or release" >&2; exit 1 ;;
    esac

# Builds the Swift app against a fresh Rust build, with the libraries for
# Wine where its engine looks.
app: ffi _place-cpu-dylib
    swift build --package-path app

# Runs the Swift tests, which call into Rust, some on the sample disks. A
# compiler warning fails the build, in the app and its tests alike; Sparkle
# comes built, so the flag reaches only Cuvee's own code.
app-test: ffi sample-disks
    swift test --package-path app -Xswiftc -warnings-as-errors

# Builds and opens the app. It drives the real engine: Apply changes the
# real runners and bottles, so work on the window with `just sample`.
[doc("Builds and opens the app on the real engine.")]
run: ffi _place-cpu-dylib _place-gst-plugin
    swift run --package-path app Cuvee

# Builds build/Cuvee.app with `just bundle`, the optimised build a user
# installs, and opens it on the real engine: Apply changes the real runners
# and bottles. `just run` builds the engine unoptimised, which makes reading
# runners and bottles many times slower, so judge speed here. Arguments go
# to the app, such as `--sample` for sample data. The app carries no update
# key, as `just run`'s does not: Cuvee installs a newer release before its
# window shows, which would replace the build under test with the published
# app. It refuses while any Cuvee.app is open: open finds the app by its
# bundle identifier, so it would bring that one forward instead of the new
# build.
[doc("Opens the optimised app on the real engine, for judging speed.")]
[positional-arguments]
run-release *args:
    #!/usr/bin/env bash
    set -euo pipefail
    app="{{justfile_directory()}}/build/Cuvee.app"
    if open_app="$(pgrep -fl "/Cuvee.app/Contents/MacOS/Cuvee")"; then
        echo "Cuvee is open: ${open_app#* }. Quit it, then run this again." >&2
        exit 1
    fi
    just --set sparkle_public_key "" bundle
    open "$app" --args "$@"

# Builds and opens the app on sample data: the engine on a scenario's
# made-up disk, built first, so no real runner or bottle changes. A first
# word names the scenario (typical when none) and the rest go to the app,
# such as `just sample allStates` for one of every state the window shows,
# or `just sample typical --appearance=light`. The scenarios are the disks
# xtask builds (`cargo run -p xtask` lists its commands); LaunchArguments in
# CuveeKit lists the other options, and the app refuses one it does not
# know, listing them.
[doc("Opens the app on a scenario's made-up disk; no real runner or bottle changes.")]
[positional-arguments]
sample *args: ffi _place-cpu-dylib _place-gst-plugin
    #!/usr/bin/env bash
    set -euo pipefail
    scenario=typical
    if [[ $# -gt 0 && $1 != -* ]]; then
        scenario="$1"
        shift
    fi
    cargo run -q -p xtask -- sample-disk "$scenario"
    swift run --package-path app Cuvee "--sample=$scenario" "$@"

# Presses sidebar rows of the sample window through the accessibility API, as
# VoiceOver does, and fails on a row that ignores the press. It launches the
# app with --sample and quits it after. The process running it, such as the
# terminal, must be allowed under Privacy & Security > Accessibility, so it
# runs locally, not in `check`.
[doc("Presses the sample window's sidebar rows as VoiceOver does; run locally.")]
ax-probe: app (sample-disk "typical")
    mkdir -p app/.build
    swiftc -O tools/ax-probe.swift -o app/.build/ax-probe
    app/.build/ax-probe "$(swift build --package-path app --show-bin-path)/Cuvee" "Yaagl OS" "Activity" "CrossOver Preview"

# The UI tests' Xcode project and build products. The project is generated
# from app/UITests/project.yml and not committed.
ui_test_project := "app/UITests/CuveeUITests.xcodeproj"
ui_test_build := "build/ui-tests"
# Apple silicon, the only Macs Cuvee runs on; a Mac lists itself for both
# architectures, and xcodebuild would otherwise pick one and warn.
ui_test_destination := "platform=macOS,arch=arm64"
# How long one UI test may take, in seconds; xcodebuild counts whole minutes.
# The longest takes about one on CI's Macs, and one that hangs would hold the
# others up until CI ends the whole job.
ui_test_limit := "180"

# Builds the UI tests without running them, so a change that breaks them
# shows without driving the window. Writes the Xcode project first with
# XcodeGen, which SwiftPM builds from tools/generate-xcodeproj.
[doc("Builds the UI tests without running them.")]
ui-test-build: (ffi "release")
    #!/usr/bin/env bash
    set -euo pipefail
    swift build --package-path tools/generate-xcodeproj -c release --product generate-xcodeproj
    "$(swift build --package-path tools/generate-xcodeproj -c release --show-bin-path)/generate-xcodeproj" app/UITests/project.yml
    xcodebuild build-for-testing -project {{ui_test_project}} -scheme CuveeUITests -destination '{{ui_test_destination}}' -derivedDataPath {{ui_test_build}} -quiet

# Drives build/Cuvee.app on sample data through its window, as a user does,
# with the UI tests in app/UITests. They take over the mouse and keyboard
# while they run, and macOS asks once for the password that allows UI
# automation, unless it was turned on without one (CONTRIBUTING.md). With no
# names it runs every test, as CI does; with names, only those: a class,
# such as `just ui-test WindowTests`, or one test, as
# `WindowTests/testName`.
[doc("Drives the app's window on sample data; takes over the screen. Names pick the tests.")]
[positional-arguments]
ui-test *names: bundle ui-test-build sample-disks
    #!/usr/bin/env bash
    set -euo pipefail
    only=()
    for name in "$@"; do only+=("-only-testing:CuveeUITests/$name"); done
    # xcodebuild runs nothing and succeeds for a name that matches no test,
    # so each name must match one of the tests the names enable first.
    if (($# > 0)); then
        listed={{ui_test_build}}/named-tests.json
        # xcodebuild refuses to write over an earlier list.
        rm -f "$listed"
        xcodebuild test-without-building -project {{ui_test_project}} -scheme CuveeUITests -destination '{{ui_test_destination}}' -derivedDataPath {{ui_test_build}} -enumerate-tests -test-enumeration-format json -test-enumeration-style flat -test-enumeration-output-path "$listed" -quiet "${only[@]}"
        unknown=0
        for name in "$@"; do
            if ! jq -e --arg id "CuveeUITests/$name" '[.values[].enabledTests[].identifier] | any(. == $id or . == $id + "()" or startswith($id + "/"))' "$listed" > /dev/null; then
                echo "No UI test is named $name." >&2
                unknown=1
            fi
        done
        ((unknown == 0)) || exit 1
    fi
    # Runs the tests the options after the first name, or all, and keeps what
    # they saw in the result bundle named first. xcodebuild passes
    # TEST_RUNNER_ variables to the tests, without the prefix.
    #
    # A Mac can come to a point where it opens no app any more, and each test
    # left then waits for its whole limit. So two in a row that the Mac
    # stopped end the run. xcodebuild still writes its result bundle when it
    # is interrupted.
    run() {
        rm -rf "$1"
        local said={{ui_test_build}}/said line stopped=0 stuck=
        rm -f "$said"
        mkfifo "$said"
        TEST_RUNNER_CUVEE_APP="$PWD/build/Cuvee.app" xcodebuild test-without-building -project {{ui_test_project}} -scheme CuveeUITests -destination '{{ui_test_destination}}' -derivedDataPath {{ui_test_build}} -test-timeouts-enabled YES -default-test-execution-time-allowance {{ui_test_limit}} -maximum-test-execution-time-allowance {{ui_test_limit}} -resultBundlePath "$@" > "$said" 2>&1 &
        local tests=$!
        while IFS= read -r line; do
            printf '%s\n' "$line"
            case $line in
                *" exceeded execution time allowance "* | *" does not have a process ID") ((stopped += 1)) ;;
                "Test Case "*" passed ("*) stopped=0 ;;
                *) continue ;;
            esac
            if ((stopped == 2)) && [[ -z $stuck ]]; then
                stuck=1
                just _ui-tests-on-a-stuck-mac
                kill -INT "$tests"
            fi
        done < "$said"
        rm -f "$said"
        [[ -z $stuck ]] || exit 1
        wait "$tests"
    }
    # bash 3.2, macOS's own, calls an empty array unbound under set -u, hence
    # the ${only[@]+…} form.
    if run {{ui_test_build}}/results.xcresult ${only[@]+"${only[@]}"}; then exit 0; fi
    # A test the Mac itself stopped says nothing of Cuvee, so it gets one more
    # go, and a warning names it. Any other failure stands.
    stopped="$(just _ui-tests-the-mac-stopped {{ui_test_build}}/results.xcresult)"
    again=()
    while read -r name; do
        echo "${GITHUB_ACTIONS:+::warning::}The Mac stopped the UI test $name; it runs once more." >&2
        again+=("-only-testing:CuveeUITests/$name")
    done <<< "$stopped"
    run {{ui_test_build}}/results-again.xcresult "${again[@]}"

# Says that the UI tests end because the Mac stopped two in a row. In CI it
# also keeps what every process is doing, to find what holds such a Mac:
# asking for that takes root, which GitHub's machines give without a password.
_ui-tests-on-a-stuck-mac:
    #!/usr/bin/env bash
    set -euo pipefail
    echo "${GITHUB_ACTIONS:+::error::}Two UI tests in a row hung or could not open the app, so the others are not run. Most likely this Mac opens no app any more: run them again on another one, or after a restart. If the same two stop again there, it is Cuvee." >&2
    [[ -n ${GITHUB_ACTIONS:-} ]] || exit 0
    ps -axo pid,ppid,stat,wchan,etime,command > {{ui_test_build}}/stuck-processes.txt
    sudo -n spindump -notarget 5 -o {{ui_test_build}}/stuck-stacks.txt || echo "::warning::spindump kept nothing" >&2

# Prints the UI tests in a result bundle that the Mac itself stopped, a name
# a line: one that hung past `ui_test_limit`, such as in a click macOS never
# carried out, and one whose app macOS did not open. Fails, saying so, where
# another test failed or no failed test is there.
_ui-tests-the-mac-stopped results:
    #!/usr/bin/env bash
    set -euo pipefail
    xcrun xcresulttool get test-results tests --path "{{results}}" --compact | jq -r '
        def why: [.. | objects | select(.nodeType? == "Failure Message") | .name];
        def by_the_mac: test("^Test exceeded execution time allowance|^Application .* does not have a process ID$");
        [.. | objects | select(.nodeType? == "Test Case" and .result == "Failed")] as $failed
        | [$failed[] | select((why | length) == 0 or (why | all(by_the_mac) | not)) | .nodeIdentifier] as $own
        | if $failed == [] then error("no failed test is in {{results}}")
          elif $own != [] then error("failed by themselves: " + ($own | join(", ")))
          else $failed[].nodeIdentifier | rtrimstr("()") end'

# Redraws Cuvee's artwork into assets/brand with meo-canvas: the app icon's
# Icon Composer document, the animated icon and the README banners.
# tools/brand is its own workspace, so nothing else here builds the Skia it
# links; the config file it is given carries the Skia archive's address.
[doc("Redraws the artwork in assets/brand with meo-canvas (tools/brand).")]
brand:
    cargo run --release --manifest-path tools/brand/Cargo.toml --config tools/brand/.cargo/config.toml -- assets/brand

# Formatting, lints and tests of the artwork tool, apart from `check`
# because it builds Skia.
[doc("Checks the artwork tool in tools/brand.")]
brand-check:
    cargo fmt --manifest-path tools/brand/Cargo.toml --check
    cargo clippy --manifest-path tools/brand/Cargo.toml --config tools/brand/.cargo/config.toml --all-targets -- -D warnings
    cargo test --release --manifest-path tools/brand/Cargo.toml --config tools/brand/.cargo/config.toml

# The oldest macOS the app runs on, as app/Package.swift declares it.
macos_minimum := "15.0"

# Compiles the app icon into `folder` as an app bundle's Resources take it:
# Assets.car for macOS 26 and later, AppIcon.icns for earlier systems, and
# AppIcon-Info.plist with the two Info.plist keys naming them. Needs Xcode 26
# or later, whose actool reads Icon Composer documents, on macOS 26 or later:
# on macOS 15, actool from Xcode 26.3 and 26.0.1 crashed on this icon in 9 of
# 10 runs, so releases are built on GitHub's xcode-27 image.
#
# actool gets absolute paths: it can resolve relative ones against the
# folder of an earlier run, such as another checkout's, and then reads and
# writes there.
[doc("Compiles assets/brand/AppIcon.icon into an app's icon resources.")]
app-icon folder:
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p "{{folder}}"
    folder="$(cd "{{folder}}" && pwd)"
    xcrun actool "$PWD/assets/brand/AppIcon.icon" --compile "$folder" --platform macosx --minimum-deployment-target {{macos_minimum}} --app-icon AppIcon --output-partial-info-plist "$folder/AppIcon-Info.plist" --output-format human-readable-text --notices --warnings --errors

# The app icon as a plain picture in the app's resources, for a run outside an
# app bundle (`just run`), where macOS has no icon for the process.
app_icon_png := "app/Sources/Cuvee/Resources/Icon/AppIcon.png"

# Its width and height in pixels: a Dock icon at its largest magnification is
# 256 points, 512 pixels on a Retina screen.
app_icon_png_size := "512"

# Rewrites the app's icon PNG from assets/brand/AppIcon.icon. Run after
# `just brand` changes the icon. Needs Xcode 26 or later, as `app-icon` does.
[doc("Rewrites the app's icon PNG from assets/brand/AppIcon.icon.")]
app-icon-png: (_app-icon-png app_icon_png)

# Fails when the app's icon PNG no longer matches assets/brand. Not part of
# `check`: actool renders the icon, and only the Xcode it was written with is
# known to give the same bytes.
[doc("Fails when the app's icon PNG is out of date.")]
check-app-icon-png:
    #!/usr/bin/env bash
    set -euo pipefail
    fresh="$(mktemp -d)"
    trap 'rm -rf "$fresh"' EXIT
    just _app-icon-png "$fresh/AppIcon.png"
    cmp "$fresh/AppIcon.png" {{app_icon_png}} || { echo "{{app_icon_png}} is out of date: run \`just app-icon-png\`" >&2; exit 1; }

_app-icon-png output:
    #!/usr/bin/env bash
    set -euo pipefail
    icon="$(mktemp -d)"
    trap 'rm -rf "$icon"' EXIT
    just --quiet app-icon "$icon" > /dev/null
    mkdir -p "$(dirname "{{output}}")"
    sips -s format png -Z {{app_icon_png_size}} "$icon/AppIcon.icns" --out "{{output}}" > /dev/null

# The app's bundle identifier, as Apple and the Keychain know it.
bundle_id := "com.cuvee"

# What the app's signature allows it beyond the hardened runtime's
# defaults; the file says why.
app_entitlements := "tools/release/Cuvee.entitlements"

# The GitHub repository whose releases carry Cuvee and its update feed.
repository := "l7aromeo/cuvee"

# The update feed every installed Cuvee reads: the appcast attached to the
# newest published release. GitHub redirects "latest" to it, and a draft or a
# pre-release never becomes the latest.
sparkle_feed_url := "https://github.com/" + repository + "/releases/latest/download/appcast.xml"

# The public half of the EdDSA key that signs updates, in base64, as Sparkle
# reads it, from `just sparkle-key`. The maintainer holds the private half;
# every installed copy checks updates against this one, so it never changes.
sparkle_public_key := "NxIuN5LulRKKb1DHfa21awspFDNDjXwyWB33/pajQac="

# Sparkle's command-line tools, from the Sparkle package SwiftPM fetched for
# the app, so they are the version of the framework the app links.
sparkle_bin := "app/.build/artifacts/sparkle/Sparkle/bin"

# The version an app or installer carries: the Cargo workspace's, the one
# place it is set.
_version:
    @cargo pkgid -p cuvee-ffi | sed 's/.*[#@]//'

# Builds build/Cuvee.app: the app in release against a release engine, its
# Info.plist, its icon, the third-party notices, and a signature with the
# hardened runtime.
#
# With no `identity` the signature is ad hoc: signed by no one, so its
# designated requirement is the code's own hash and changes with every build;
# the Keychain then asks again after each update. A release is signed with
# Cuvee's certificate instead: `identity` is its SHA-1 hash and `keychain` the
# keychain file holding it (`just signing-keychain`). Either way macOS asks
# the user to allow the first open, as the certificate is not Apple's.
[doc("Builds build/Cuvee.app, signed ad hoc or with a given identity.")]
bundle identity="" keychain="": (ffi "release") cpu-dylib gst-plugin
    #!/usr/bin/env bash
    set -euo pipefail
    just check-release-lib
    version="$(just _version)"
    # Assembled in a staging folder and moved into place whole: Launch
    # Services remembers a path it saw as a half-built bundle, without its
    # Info.plist, and then shows it with a blank document icon.
    rm -rf build/staging build/icon
    swift build --package-path app -c release --product Cuvee
    bin="$(swift build --package-path app -c release --show-bin-path)"
    mkdir -p build/staging/Cuvee.app/Contents/MacOS build/staging/Cuvee.app/Contents/Resources
    cp "$bin/Cuvee" build/staging/Cuvee.app/Contents/MacOS/Cuvee
    # Frameworks the app links, such as Sparkle, go in Contents/Frameworks,
    # copied with ditto to keep their symbolic links.
    for framework in "$bin"/*.framework; do
        if [ -e "$framework" ]; then
            mkdir -p build/staging/Cuvee.app/Contents/Frameworks
            ditto "$framework" "build/staging/Cuvee.app/Contents/Frameworks/$(basename "$framework")"
        fi
    done
    # The libraries the engine installs into a runner sit there too; nothing
    # links them. The program that checks Metal for it is a helper.
    mkdir -p build/staging/Cuvee.app/Contents/Frameworks build/staging/Cuvee.app/Contents/Helpers
    cp {{cpu_dylib}} {{arm_dylib}} {{d3dmetal_dylib}} build/staging/Cuvee.app/Contents/Frameworks/
    cp {{metal_check}} build/staging/Cuvee.app/Contents/Helpers/
    # So does the GStreamer plugin it installs.
    cp {{gst_plugin}}/libgstlibav.dylib build/staging/Cuvee.app/Contents/Frameworks/
    # The executable looks for them there. SwiftPM's search paths outside
    # the system point into the build machine's toolchains, which name the
    # builder's home folder and which an installed app has no use for, so
    # they go; the signature that changes is made again below.
    executable=build/staging/Cuvee.app/Contents/MacOS/Cuvee
    otool -l "$executable" | awk '/cmd LC_RPATH/ { getline; getline; print $2 }' | while read -r rpath; do
        case "$rpath" in
            /usr/lib/* | @*) ;;
            *) install_name_tool -delete_rpath "$rpath" "$executable" 2> /dev/null ;;
        esac
    done
    install_name_tool -add_rpath @executable_path/../Frameworks "$executable" 2> /dev/null
    # The linker's debug map names every source folder and object file on
    # the build machine; nothing reads it in an installed app.
    strip -S "$executable"
    # SwiftPM writes a target's resources as a bundle beside the executable;
    # an app finds them in Contents/Resources.
    for resources in "$bin"/*.bundle; do
        if [ -e "$resources" ]; then cp -R "$resources" build/staging/Cuvee.app/Contents/Resources/; fi
    done
    just app-icon build/icon
    cp build/icon/Assets.car build/icon/AppIcon.icns build/staging/Cuvee.app/Contents/Resources/
    # The licences of the code the app carries ask to travel with it.
    cp THIRD_PARTY_NOTICES.txt build/staging/Cuvee.app/Contents/Resources/
    plist=build/staging/Cuvee.app/Contents/Info.plist
    plutil -create xml1 "$plist"
    plutil -insert CFBundleIdentifier -string {{bundle_id}} "$plist"
    plutil -insert CFBundleExecutable -string Cuvee "$plist"
    plutil -insert CFBundlePackageType -string APPL "$plist"
    plutil -insert CFBundleInfoDictionaryVersion -string 6.0 "$plist"
    plutil -insert CFBundleName -string Cuvee "$plist"
    plutil -insert CFBundleDisplayName -string Cuvee "$plist"
    plutil -insert CFBundleShortVersionString -string "$version" "$plist"
    plutil -insert CFBundleVersion -string "$version" "$plist"
    plutil -insert LSMinimumSystemVersion -string {{macos_minimum}} "$plist"
    plutil -insert LSApplicationCategoryType -string public.app-category.utilities "$plist"
    plutil -insert NSHighResolutionCapable -bool true "$plist"
    # Sparkle's settings. The app runs its own check at launch, so Sparkle's
    # schedule, and the prompt asking the user to allow it, stay off. An
    # update must carry a valid EdDSA signature before it is unpacked, and
    # the feed and its release notes must be signed too.
    plutil -insert SUFeedURL -string "{{sparkle_feed_url}}" "$plist"
    if [ -n "{{sparkle_public_key}}" ]; then plutil -insert SUPublicEDKey -string "{{sparkle_public_key}}" "$plist"; fi
    plutil -insert SUEnableAutomaticChecks -bool false "$plist"
    plutil -insert SUVerifyUpdateBeforeExtraction -bool true "$plist"
    plutil -insert SURequireSignedFeed -bool true "$plist"
    # Cuvee's own certificate, which the app compares with the leaf of its
    # signature: only a match is a release, whose Apple session is the
    # user's real one. Written whatever `identity` is, so a build signed ad
    # hoc or with another certificate names one it is not signed with and
    # keeps a session of its own. The signature seals it.
    if [ -n "{{signing_certificate_sha1}}" ]; then plutil -insert CuveeSigningCertificateSHA1 -string "{{signing_certificate_sha1}}" "$plist"; fi
    # The icon's keys as actool wrote them, merged rather than restated.
    /usr/libexec/PlistBuddy -c "Merge build/icon/AppIcon-Info.plist" "$plist"
    plutil -lint "$plist"
    just _sign build/staging/Cuvee.app "{{identity}}" "{{keychain}}"
    rm -rf build/Cuvee.app
    mv build/staging/Cuvee.app build/Cuvee.app
    rmdir build/staging

# Signs an app with the hardened runtime, ad hoc when `identity` is empty,
# then verifies it and prints its designated requirement. No secure
# timestamp: only notarisation checks one, and a self-signed app is not
# notarised.
#
# Code inside the app is signed first, innermost first, because a signature
# seals the signatures of the code it contains: each framework's helpers
# (Sparkle's XPC services, Updater.app and Autoupdate), then the framework,
# then loose libraries such as cuvee.dylib and the GStreamer plugins, and
# Cuvee's own helper programs, then the app. A framework's helper keeps the entitlements it was built
# with, such as the downloader's sandbox. The app gets Cuvee's own
# entitlements.
_sign app identity keychain:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -n "{{identity}}" ] && [ -z "{{keychain}}" ]; then echo "an identity needs the keychain holding it" >&2; exit 1; fi
    sign() {
        if [ -z "{{identity}}" ]; then
            codesign --force --sign - --options runtime "$@"
        else
            codesign --force --sign "{{identity}}" --keychain "{{keychain}}" --options runtime --timestamp=none "$@"
        fi
    }
    for framework in "{{app}}"/Contents/Frameworks/*.framework; do
        if [ ! -e "$framework" ]; then continue; fi
        current="$framework/Versions/Current"
        for helper in "$current"/XPCServices/*.xpc "$current"/*.app "$current"/Autoupdate; do
            if [ -e "$helper" ]; then sign --preserve-metadata=entitlements "$helper"; fi
        done
        sign "$framework"
    done
    for code in "{{app}}"/Contents/Frameworks/*.dylib "{{app}}"/Contents/Helpers/*; do
        if [ -e "$code" ]; then sign "$code"; fi
    done
    sign --entitlements "{{app_entitlements}}" "{{app}}"
    codesign --verify --deep --strict "{{app}}"
    # An ad hoc signature's requirement is implied, printed after a `#`.
    codesign --display --requirements - "{{app}}" 2>&1 | grep -E '^(# )?designated =>'

# Opens a keychain file in `folder` holding the code-signing identity in
# `p12`, whose password is in CUVEE_SIGNING_P12_PASSWORD, and prints the
# identity's SHA-1 hash for `just bundle`. The keychain is never added to the
# search list and has a random password nobody keeps: codesign is pointed at
# it by path, and it is deleted with `security delete-keychain` when done.
[doc("Imports a .p12 into a new keychain file and prints its identity's hash.")]
signing-keychain p12 folder:
    #!/usr/bin/env bash
    set -euo pipefail
    : "${CUVEE_SIGNING_P12_PASSWORD:?set it to the password of the .p12 file}"
    keychain="$(cd "{{folder}}" && pwd)/signing.keychain-db"
    keychain_password="$(openssl rand -base64 32)"
    security create-keychain -p "$keychain_password" "$keychain"
    # No timeout and no lock on sleep, so a long build still finds it open.
    security set-keychain-settings "$keychain"
    security unlock-keychain -p "$keychain_password" "$keychain"
    security import "{{p12}}" -k "$keychain" -f pkcs12 -P "$CUVEE_SIGNING_P12_PASSWORD" -T /usr/bin/codesign > /dev/null
    # Lets codesign use the key without a dialog, which a runner cannot answer.
    security set-key-partition-list -S apple-tool:,apple: -s -k "$keychain_password" "$keychain" > /dev/null
    identities="$(security find-identity -p codesigning "$keychain" | sed -n 's/^ *[0-9]*) \([0-9A-F]\{40\}\) .*/\1/p' | sort -u)"
    if [ "$(printf '%s\n' "$identities" | grep -c .)" != 1 ]; then
        echo "{{p12}} must hold exactly one code-signing identity" >&2
        exit 1
    fi
    echo "$identities"

# Days Cuvee's own certificate is valid. Long, because an expired
# certificate cannot sign, and a new one has a new hash: the designated
# requirement changes and every user's Keychain asks once more after the
# update that brings it.
signing_certificate_days := "7305"

# The SHA-1 of Cuvee's signing certificate, as `just signing-certificate`
# prints it. A release signed with any other certificate has a different
# designated requirement, and every user's Keychain asks again, so a release
# refuses one. `just bundle` writes it into Info.plist, where the app reads
# it to tell a release from a development build. The maintainer holds the
# certificate and its private key.
signing_certificate_sha1 := "A544DBE3CDE5E7B4FC1A12550DD14505EABE5CB7"

# Creates Cuvee's code-signing certificate, self-signed, as
# `folder`/Cuvee.p12 with the password in CUVEE_SIGNING_P12_PASSWORD, and
# prints its SHA-1 for `signing_certificate_sha1`. For the maintainer to run
# once; the .p12 then goes into a backup and, for releases, the workflow's
# secrets (CONTRIBUTING.md). The private key exists nowhere else.
[doc("Creates Cuvee's self-signed code-signing certificate as a .p12 (owner only).")]
signing-certificate folder: (_signing-certificate folder "Cuvee" signing_certificate_days)

# A throwaway certificate for testing the signing recipes, valid for a day.
[doc("Creates a throwaway code-signing certificate for tests, as a .p12.")]
test-signing-certificate folder: (_signing-certificate folder "Cuvee Test" "1")

# A self-signed RSA certificate limited to code signing, and its key, packed
# into `folder`/<name>.p12 with algorithms `security import` reads. Never
# over an existing .p12, which may hold the only copy of a key, and readable
# by its owner only. The key's PEM file is deleted once packed. Prints the
# certificate's name, expiry and SHA-1, nothing private.
_signing-certificate folder name days:
    #!/usr/bin/env bash
    set -euo pipefail
    : "${CUVEE_SIGNING_P12_PASSWORD:?set it to the password the .p12 file gets}"
    p12="{{folder}}/{{name}}.p12"
    if [ -e "$p12" ]; then echo "$p12 already exists" >&2; exit 1; fi
    umask 077
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' EXIT
    openssl req -x509 -newkey rsa:3072 -noenc -quiet -keyout "$work/key.pem" -out "$work/cert.pem" \
        -days {{days}} -subj "/CN={{name}}" \
        -addext "basicConstraints=critical,CA:FALSE" \
        -addext "keyUsage=critical,digitalSignature" \
        -addext "extendedKeyUsage=critical,codeSigning" 2> "$work/req.log" || { cat "$work/req.log" >&2; exit 1; }
    mkdir -p "{{folder}}"
    openssl pkcs12 -export -inkey "$work/key.pem" -in "$work/cert.pem" -name "{{name}}" \
        -certpbe PBE-SHA1-3DES -keypbe PBE-SHA1-3DES -macalg sha1 \
        -passout env:CUVEE_SIGNING_P12_PASSWORD -out "$p12"
    echo "wrote $p12"
    openssl x509 -in "$work/cert.pem" -noout -subject -enddate
    echo "signing_certificate_sha1: $(openssl x509 -in "$work/cert.pem" -noout -fingerprint -sha1 | sed 's/.*=//; s/://g')"

# Packs build/Cuvee.app into build/Cuvee-<version>.dmg, a disk image to drag
# the app from into Applications, with its SHA-256 beside it. `identity` and
# `keychain` sign the app as `bundle` says.
[doc("Builds build/Cuvee-<version>.dmg and its checksum.")]
dmg identity="" keychain="": (bundle identity keychain)
    #!/usr/bin/env bash
    set -euo pipefail
    just check-bundle-paths build/Cuvee.app
    version="$(just _version)"
    rm -rf build/dmg build/Cuvee-*.dmg build/Cuvee-*.dmg.sha256
    mkdir -p build/dmg
    ditto build/Cuvee.app build/dmg/Cuvee.app
    ln -s /Applications build/dmg/Applications
    # diskutil image, which macOS 27 names as hdiutil's replacement.
    diskutil image create from --format UDZO --volumeName Cuvee build/dmg "build/Cuvee-$version.dmg"
    rm -rf build/dmg
    (cd build && shasum -a 256 "Cuvee-$version.dmg" > "Cuvee-$version.dmg.sha256")

# Checks build/Cuvee-<version>.dmg as someone who downloads it gets it: its
# SHA-256 file, the image's own checksum, which Finder verifies before it
# opens the image (`diskutil image` has no verify, and its attach checks
# none), then, mounted read-only, the volume's name, the Applications link,
# an app identical to build/Cuvee.app with the same permissions, and its
# signature.
[doc("Checks build/Cuvee-<version>.dmg against build/Cuvee.app.")]
check-dmg:
    #!/usr/bin/env bash
    set -euo pipefail
    version="$(just _version)"
    image="build/Cuvee-$version.dmg"
    (cd build && shasum -a 256 -c "Cuvee-$version.dmg.sha256")
    if ! hdiutil verify -quiet "$image"; then echo "$image fails its own checksum" >&2; exit 1; fi
    folder="$(mktemp -d)"
    # Made by the attach and removed by the eject.
    mount="$folder/Cuvee"
    trap 'if [ -d "$mount" ]; then diskutil eject "$mount" > /dev/null; fi; rmdir "$folder"' EXIT
    diskutil image attach --readOnly --nobrowse --mountPoint "$mount" "$image" > /dev/null
    name="$(diskutil info -plist "$mount" | plutil -extract VolumeName raw -)"
    if [ "$name" != Cuvee ]; then echo "$image names its volume $name, not Cuvee" >&2; exit 1; fi
    entries="$(ls -A "$mount" | tr '\n' ' ')"
    if [ "$entries" != "Applications Cuvee.app " ]; then echo "$image holds $entries" >&2; exit 1; fi
    link="$(readlink "$mount/Applications")"
    if [ "$link" != /Applications ]; then echo "$image links Applications to $link" >&2; exit 1; fi
    diff -r --no-dereference build/Cuvee.app "$mount/Cuvee.app"
    modes() { (cd "$1" && find . -exec stat -f '%Sp %N' {} + | sort); }
    diff <(modes build/Cuvee.app) <(modes "$mount/Cuvee.app")
    codesign --verify --deep --strict "$mount/Cuvee.app"
    echo "$image holds build/Cuvee.app, signed and intact"

# Fails when any file in `app` contains the builder's home folder or another
# path under /Users. Such a path is private (AGENTS.md), and a DMG would
# carry it to everyone who downloads Cuvee; `just dmg` runs this first.
[doc("Fails when an app bundle contains a path under a home folder.")]
check-bundle-paths app="build/Cuvee.app":
    #!/usr/bin/env bash
    set -euo pipefail
    found=0
    while IFS= read -r -d '' file; do
        # grep finding nothing is the good case, not a failure. Its language is
        # set by env: with `LC_ALL=C grep`, bash changes its own and then puts
        # it back, where Homebrew's can crash in the copy that $( ) makes.
        count="$({ env LC_ALL=C grep -a -o -F -e "$HOME" -e /Users/ "$file" || true; } | wc -l | tr -d ' ')"
        if [ "$count" != 0 ]; then
            echo "${file#"{{app}}"/} names a home folder $count times" >&2
            found=1
        fi
    done < <(find "{{app}}" -type f -print0)
    if [ "$found" != 0 ]; then echo "{{app}} must not ship as it is" >&2; exit 1; fi
    echo "{{app}} names no home folder"

# Fails when the engine library `lib` holds any of cuvee-core's test support:
# its `testing` modules or the test-only Engine methods that build sample
# disks. xtask depends on cuvee-core with `test-support` as a normal
# dependency, and Cargo turns a feature on for everything one build selects,
# so a release build of more than `-p cuvee-ffi` would ship them. Names are
# matched as Rust's v0 mangling writes them, length first. `just bundle` runs
# this before it signs anything.
[doc("Fails when the release engine library holds cuvee-core's test support.")]
check-release-lib lib="target/release/libcuvee_ffi.a":
    #!/usr/bin/env bash
    set -euo pipefail
    if [ ! -f "{{lib}}" ]; then echo "{{lib}} does not exist: build it with just ffi release" >&2; exit 1; fi
    # Xcode's nm cannot read the bitcode of Rust's own standard library
    # objects and fails on them; the engine's objects it reads, and a list
    # without cuvee-core's symbols is a read that went wrong.
    symbols="$(nm -j "{{lib}}" 2> /dev/null || true)"
    if ! grep -q 10cuvee_core <<< "$symbols"; then echo "nm read none of cuvee-core's symbols in {{lib}}" >&2; exit 1; fi
    # CUVEE_TEST_SUPPORT is a marker every build with test support keeps,
    # whatever else of it the library holds; the rest are that support's
    # modules and the seams it adds to the engine, by their mangled names.
    # grep finding nothing is the good case, not a failure.
    found="$({ grep -E \
        -e 18CUVEE_TEST_SUPPORT -e 7testing -e 11AcceptApple -e 9keep_dxmt -e 9keep_gptk \
        -e 13with_verifier -e 18with_process_probe -e 10with_apple -e 11with_github \
        -e 11answer_file -e 13download_file -e 11AppleClient5local -e 12GithubClient5local \
        <<< "$symbols" || true; } | wc -l | tr -d ' ')"
    if [ "$found" != 0 ]; then
        echo "{{lib}} holds $found symbols of cuvee-core's test support and must not ship" >&2
        exit 1
    fi
    echo "{{lib}} holds none of cuvee-core's test support"

# Builds build/Cuvee-<version>.dmg as a release is built: signed with the
# certificate in `p12`, whose password is in CUVEE_SIGNING_P12_PASSWORD, and
# carrying sparkle_public_key. Refuses a certificate other than
# signing_certificate_sha1's, and an app that does not then read as a
# release. The keychain the certificate is opened in lives in a temporary
# folder for this run only. Publishes nothing.
[doc("Builds the DMG as a release is built, from Cuvee's .p12; publishes nothing.")]
release-dmg p12:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -z "{{signing_certificate_sha1}}" ]; then echo "signing_certificate_sha1 is empty: set it to the certificate's SHA-1" >&2; exit 1; fi
    if [ -z "{{sparkle_public_key}}" ]; then echo "sparkle_public_key is empty: the app would carry no key to check updates with" >&2; exit 1; fi
    folder="$(mktemp -d)"
    trap 'if [ -e "$folder/signing.keychain-db" ]; then security delete-keychain "$folder/signing.keychain-db"; fi; rm -rf "$folder"' EXIT
    identity="$(just signing-keychain "{{p12}}" "$folder")"
    if [ "$identity" != "{{signing_certificate_sha1}}" ]; then
        echo "{{p12}} holds the certificate $identity, not signing_certificate_sha1 {{signing_certificate_sha1}}" >&2
        exit 1
    fi
    # Passed on, as a nested just reads the justfile afresh.
    just --set sparkle_public_key "{{sparkle_public_key}}" --set signing_certificate_sha1 "{{signing_certificate_sha1}}" \
        dmg "$identity" "$folder/signing.keychain-db"
    just check-build-kind release

# Checks that `app` reads as a `kind` build, release or development, as the
# app reads its own: the leaf certificate of its signature against the one
# its Info.plist names. Run after `just bundle`, whose engine library the
# check's test links.
[doc("Checks a built Cuvee.app reads as a release or a development build.")]
check-build-kind kind app="build/Cuvee.app":
    #!/usr/bin/env bash
    set -euo pipefail
    app="$(cd "$(dirname "{{app}}")" && pwd)/$(basename "{{app}}")"
    test=aBuiltAppReadsAsTheKindItsCertificateMakesIt
    if ! output="$(cd app && CUVEE_SIGNED_APP="$app" CUVEE_SIGNED_APP_KIND="{{kind}}" swift test --filter "$test" 2>&1)"; then
        echo "$output" >&2
        echo "{{app}} does not read as a {{kind}} build" >&2
        exit 1
    fi
    # A filter that matches nothing, or a skipped test, also exits 0.
    if ! grep -qF "Test $test() passed" <<< "$output"; then
        echo "$output" >&2
        echo "the check of {{app}} did not run" >&2
        exit 1
    fi
    echo "{{app}} reads as a {{kind}} build"

# Creates the EdDSA key that signs Cuvee's updates: writes the private key to
# `file`, which must not exist, and prints the public key for
# `sparkle_public_key`. For the maintainer to run once; the private key then
# goes into the release workflow's secrets and a backup (CONTRIBUTING.md).
# Sparkle's own generate_keys would keep it in the login keychain instead.
[doc("Creates the EdDSA key that signs updates (maintainer only).")]
sparkle-key file:
    #!/usr/bin/env bash
    set -euo pipefail
    public="$(swift tools/release/ed25519.swift generate "{{file}}")"
    echo "wrote {{file}}"
    echo "sparkle_public_key: $public"

# Writes build/appcast.xml, the update feed announcing
# build/Cuvee-<version>.dmg: one item with the DMG's address on this
# version's release, its EdDSA signature, and the version's changelog as its
# release notes. The private key is read from SPARKLE_ED_PRIVATE_KEY and
# reaches Sparkle on standard input only. Run `just dmg` first. The feed is
# checked after, in the same run, so values given with `--set` apply to the
# check too.
[doc("Writes build/appcast.xml for the DMG, signed with the update key.")]
appcast: _check-sparkle-key && check-appcast
    #!/usr/bin/env bash
    set -euo pipefail
    version="$(just _version)"
    dmg="build/Cuvee-$version.dmg"
    if [ ! -f "$dmg" ]; then echo "$dmg is missing: run \`just dmg\` first" >&2; exit 1; fi
    # generate_appcast reads every archive in its folder, so it gets a folder
    # with this DMG alone, and the version's notes beside it under its name.
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' EXIT
    cp "$dmg" "$work/"
    just changelog-notes "$version" > "$work/Cuvee-$version.md"
    printf '%s' "$SPARKLE_ED_PRIVATE_KEY" | "{{sparkle_bin}}/generate_appcast" --ed-key-file - \
        --download-url-prefix "https://github.com/{{repository}}/releases/download/v$version/" \
        --embed-release-notes --maximum-deltas 0 -o "$work/appcast.xml" "$work"
    mv "$work/appcast.xml" build/appcast.xml

# Fails unless build/appcast.xml announces build/Cuvee-<version>.dmg and
# nothing else: one item, with the DMG's address, version and length, an
# EdDSA signature that sparkle_public_key accepts, and a feed signature
# Sparkle accepts. Needs SPARKLE_ED_PRIVATE_KEY, as sign_update checks the
# feed against the key's public half.
[doc("Fails unless build/appcast.xml matches the DMG it announces.")]
check-appcast: _check-sparkle-key
    #!/usr/bin/env bash
    set -euo pipefail
    version="$(just _version)"
    dmg="build/Cuvee-$version.dmg"
    feed=build/appcast.xml
    field() { xmllint --xpath "$1" "$feed"; }
    problems=0
    expect() {
        if [ "$2" != "$3" ]; then
            echo "$feed: $1 is \"$2\", not \"$3\"" >&2
            problems=1
        fi
    }
    expect "the number of items" "$(field 'count(//item)')" 1
    expect "the download address" "$(field 'string(//item/enclosure/@url)')" "https://github.com/{{repository}}/releases/download/v$version/Cuvee-$version.dmg"
    expect "the version" "$(field 'string(//item/*[local-name()="version"])')" "$version"
    expect "the version shown" "$(field 'string(//item/*[local-name()="shortVersionString"])')" "$version"
    expect "the length" "$(field 'string(//item/enclosure/@length)')" "$(stat -f %z "$dmg")"
    if [ "$problems" != 0 ]; then exit 1; fi
    swift tools/release/ed25519.swift verify "{{sparkle_public_key}}" "$dmg" "$(field 'string(//item/enclosure/@*[local-name()="edSignature"])')"
    printf '%s' "$SPARKLE_ED_PRIVATE_KEY" | "{{sparkle_bin}}/sign_update" --verify --ed-key-file - "$feed"

# Fails unless SPARKLE_ED_PRIVATE_KEY is the key whose public half the app
# carries: an update signed with any other is one no installed copy accepts.
_check-sparkle-key:
    #!/usr/bin/env bash
    set -euo pipefail
    : "${SPARKLE_ED_PRIVATE_KEY:?set it to the private EdDSA key that signs updates}"
    if [ -z "{{sparkle_public_key}}" ]; then echo "sparkle_public_key is empty: the app would carry no key to check updates with" >&2; exit 1; fi
    if [ "$(printf '%s' "$SPARKLE_ED_PRIVATE_KEY" | swift tools/release/ed25519.swift public)" != "{{sparkle_public_key}}" ]; then
        echo "SPARKLE_ED_PRIVATE_KEY is not the key whose public half is sparkle_public_key" >&2
        exit 1
    fi
