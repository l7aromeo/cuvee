import CuveeKit

/// What each checkbox changes on disk and how to undo it, in plain words.
/// Shown by the info button beside it.
enum InfoText {
    static func wine(_ kind: RunnerKind) -> String {
        switch kind {
        case .crossover:
            """
            Changes two of CrossOver's Wine libraries (winemac.so and win32u.so) inside the app, and \
            D3DMetal in each of its GPTK folders whose build Cuvee knows, so every bottle reports the \
            NVIDIA GeForce card picked below, with driver 999.99. Each CrossOver bottle that uses \
            D3DMetal or DXMT gets the matching card name too, once Wine reports it. Every CrossOver \
            shares the bottles, so they get it only while every CrossOver picks the same card.

            \(cardPick)

            The original files are kept in ~/Library/Application Support/Cuvee, once, before the first \
            change. Restore Original puts them back at once, however often the card changed since; a \
            bottle keeps the card name while another CrossOver still reports it. Updating CrossOver \
            also replaces the patched files.
            """
        case .yaagl:
            """
            Yaagl comes as one edition per game and region, such as Yaagl, Yaagl OS, Yaagl HSR or \
            Yaagl ZZZ OS. Each edition has its own Wine and game prefix, so each is a row of its own and \
            is patched separately.

            The patch makes an edition report the NVIDIA GeForce card picked below everywhere a game looks: in \
            Wine itself (Windows' device list, WMI and the registry), in DXGI and in NVAPI. It patches \
            two of the edition's Wine libraries (winemac.so and win32u.so), adds the GPU options to \
            DXMT's dxmt.conf and turns on DXMT's NVIDIA mode in its prefix.

            DXMT has a built-in AMD profile for Genshin Impact and Zenless Zone Zero, whichever edition \
            runs them; these settings override it, so those games see the NVIDIA card too. Under a \
            backend other than DXMT, games see the NVIDIA identity in Wine only.

            \(cardPick)

            Quit the edition before Apply or Restore Original. That puts back its Wine's original \
            libraries at once, however often the card changed since: they are kept in \
            ~/Library/Application Support/Cuvee, once, before the first change. It also removes every \
            setting Cuvee added, leaving your own settings as they were. Use it if a game misbehaves.
            """
        }
    }

    /// What the switch at the top of a page does, and what it leaves.
    static func everything(_ kind: RunnerKind) -> String {
        let parts =
            switch kind {
            case .crossover:
                "GPU identity, the Fixes and features switches, the Game Porting Toolkit, DXMT and the bottles"
            case .yaagl: "GPU identity and DXMT"
            }
        return """
            Queues everything on this page that is off, as you could by hand: \(parts). What is there from an \
            earlier version of Cuvee, or older than the version its picker shows, is updated. Nothing \
            changes until you press Apply.

            It never changes the card, a version or a setting you picked, and never goes back to an older \
            version. What is greyed out stays as it is.

            Turning it off takes back what is queued on this page. Once everything is applied, turning it off \
            queues putting everything back instead: Apply then takes out what Cuvee changed here. A bottle \
            keeps its files while another CrossOver still has Cuvee's.
            """
    }

    /// What picking a card means, for every runner.
    static let cardPick = """
        Each runner reports the card picked for it: the RTX 4090 unless you pick another. Games \
        sometimes choose their default graphics quality preset from the GPU they detect. NVIDIA offers \
        DLSS Multi Frame Generation on RTX 50 Series cards. Picking a card other than the one in place \
        queues GPU identity; Apply makes the change.
        """

    static let appleAccount = """
        You sign in on Apple's own page, shown inside Cuvee. Your password goes only to Apple: Cuvee \
        never sees or stores it.

        After you sign in, Cuvee keeps the cookies Apple sets in its secrets file, sealed with a key \
        that only your Keychain holds, and uses them only to list and download the toolkit. Sign Out \
        deletes them.
        """

    static let gptkInstall = """
        Installs Apple's Game Porting Toolkit into this CrossOver app: downloads the chosen toolkit from \
        Apple, checks that Apple signed it, and replaces the D3DMetal files inside the app \
        (lib/apple_gptk) with it, signing its Windows DLLs. A toolkit that carries CrossArchitecture \
        replaces CrossOver's own in lib/apple_crossarchitecture too, where CrossOver has that folder; \
        the two change together or not at all. The last two toolkits downloaded are kept, checked again \
        before each use, so installing one again downloads nothing.

        Before the first install, CrossOver's own copy is kept in ~/Library/Application Support/Cuvee. \
        Restore Original puts it back at once, whichever toolkits were installed since. A copy \
        another tool had already replaced is not CrossOver's own and is not kept.
        """

    static let gptkTerms = """
        Apple offers the Game Porting Toolkit to developers under its own terms. Cuvee downloads it \
        with your Apple Developer account, so the terms apply to you. Read them before the first \
        download; Cuvee asks only once.
        """

    static let gptkBottle = """
        Copies GPTK's nvapi64.dll and nvngx.dll into this bottle and makes the bottle trust Cuvee's \
        certificate, for games that check the DLL in system32. Copies them from the CrossOver whose page \
        it is ticked on, which needs Cuvee's GPTK.

        On macOS 26 or later it also turns DLSS on, as CrossOver's own setting does \
        (D3DM_ENABLE_METALFX=1 and DXMT_ENABLE_NVEXT=1), unless the bottle sets it itself. Without it \
        D3DMetal reports an AMD card.

        The files they replace are kept. Restore Original puts them back and turns DLSS off only \
        where Cuvee turned it on.
        """

    /// What the switches say of a patch that is in place but not whole or not
    /// this version's.
    static let switchPutRight =
        "Where the patch is not whole, or an earlier Cuvee wrote it, the badge says so and the button beside it puts "
        + "that right."

    static let wineloader = """
        Wine tells every Windows program where its loader is, in a variable named WINELOADER. Some \
        games read it as a sign they run under Wine and turn NVIDIA features off: Horizon Forbidden \
        West, for one, then offers no DLSS Frame Generation.

        With Hide WINELOADER from games turned on, Cuvee renames the variable in Wine's ntdll.so and in each dbghelp.dll, and has \
        CrossOver's launcher remove it before Wine starts, so games no longer see it. ntdll.so is \
        signed again; dbghelp.dll is left without CodeWeavers' signature, which no longer covers it. \
        Debugger backtraces of a crashing game may then name fewer of its parts.

        Until a change is queued, the switch shows what the files hold now, and reads on while any of \
        them hides it. \(switchPutRight) Turning it off puts CrossOver's own files back, as Restore \
        Originals does.

        \(launcherByAnotherVersion)
        """

    static let launcherEnv = """
        A game double-clicked in CrossOver, or opened from its app in ~/Applications/CrossOver, \
        starts through that launcher app and runs inside it. macOS started the launcher app without \
        the bottle's variables, so a setting read only when a program starts, such as \
        ROSETTA_ADVERTISE_AVX, is lost: the game starts as if the bottle did not set it.

        With Start launcher apps with the bottle's variables turned on, Cuvee adds a block to \
        CrossOver's launcher, bin/wine. When a launcher app lacks any of the bottle's variables, or \
        holds a different value, the block starts that launcher app again with all of them, once, \
        and the game starts from there. Metal reads its MTL_ settings once, as the launcher app \
        starts, so they are passed too, the HUD's and frame capture's included. Metal's HUD and \
        frame capture in a launcher start need this switch. With either on, Metal opens the app's \
        shader cache as it starts, before Cuvee can raise its limit, so while Keep more compiled \
        shaders is on, the block sets the cache's folder aside until Cuvee's library puts it back, \
        seconds later. Run with Options and Run Command start a game without its launcher app, so \
        they are not affected.

        Until a change is queued, the switch shows what the launcher holds now. Turning it off puts \
        CrossOver's own launcher back, as Restore Originals does, keeping WINELOADER hidden if it is. \
        Earlier version means a block an earlier Cuvee wrote: 0.3.0's missed Arm bottles' launcher \
        apps, and 0.4.0's let the HUD open the cache with macOS's 1 GB limit. The button beside it \
        writes the current one.

        \(launcherByAnotherVersion)
        """

    /// What the two switches that edit CrossOver's launcher say of one
    /// holding lines another version of Cuvee wrote.
    static let launcherByAnotherVersion = """
        Another version's edit means the launcher holds lines another version of Cuvee wrote, in a \
        form this one can't change, so neither switch changes it. To take them out, turn that switch \
        off in the version of Cuvee that wrote them, or reinstall CrossOver.
        """

    static let cpuFeatures = """
        Rosetta runs an Intel bottle's programs on a CPU no real Intel or AMD one matches: it does not \
        announce some features it has, stops a program at a few instructions a real CPU runs, reports \
        some faults differently, and never fires a hardware breakpoint. Copy protection that checks \
        the CPU against real hardware then refuses to start or crashes.

        With Fill in CPU features Rosetta lacks turned on, Cuvee adds a load command for its own \
        library to CrossOver's Intel ntdll.so, signed again, so every Wine program of an Intel bottle \
        loads it. The library announces CLFLUSHOPT, PREFETCHW, CLWB and RDPID, runs the few \
        instructions Rosetta lacks, reports faults as Windows does and makes hardware breakpoints \
        fire. Each instruction it runs costs about 18 µs, and a breakpoint makes the code on its \
        page slow. Arm bottles are not affected.

        Until a change is queued, the switch shows what ntdll.so holds now. \(switchPutRight) \
        Turning it off takes its changes out of ntdll.so and keeps what the other switches changed \
        there. The library goes too, unless another switch still uses it.
        """

    static let shaderCache = """
        macOS keeps at most 1 GB of compiled shaders for each game. A game that needs more compiles \
        the rest again on every launch, which can take minutes. A game that needs less gains nothing.

        With Keep more compiled shaders turned on, each game in this CrossOver's bottles, Intel and \
        Arm, can keep up to the size picked here. That is a limit, not space taken up front, but \
        games then use more of your disk. The first launch still compiles everything.

        Cuvee adds a load command for its own library to CrossOver's ntdll.so, signed again. The \
        library raises the limit inside the running game; no file of macOS changes. Anti-cheat may \
        object to a setting changed in the running game.

        Until a change is queued, the switch and the size show what the files hold now. \
        \(switchPutRight) Turning it off brings back macOS's own 1 GB, and larger caches are cut \
        down to it.
        """

    static let rayTracing = """
        Some games use opacity micromaps, an NVIDIA feature for ray tracing through leaves and \
        fences. Apple's D3DMetal stops at them, so the game closes as soon as ray tracing is on.

        With Fix ray tracing crashes turned on, games in this CrossOver's bottles, Intel and Arm, \
        run without opacity micromaps. The picture stays the same, unless a game marks such geometry \
        as solid, and ray tracing gets no faster. It reaches games that run on the newest Game \
        Porting Toolkit 4's D3DMetal, not on an older one a bottle may use. Where this CrossOver's \
        D3DMetal is missing or too old, a Game Porting Toolkit install queued in its GPTK row lets \
        the switch turn on in the same Apply.

        Cuvee adds a load command for its own library to CrossOver's ntdll.so, signed again, and \
        puts a second library for D3DMetal beside it. No file of D3DMetal changes. Both libraries \
        run inside the game, which anti-cheat may object to. The one for D3DMetal works only while a \
        released Cuvee is in the Applications folder.

        Until a change is queued, the switch shows what the files hold now. \(switchPutRight) \
        Turning it off takes its setting out. Each library goes too, unless another switch still \
        uses it, as Multi frame generation does.
        """

    static let framePacing = """
        On, the default, Cuvee shows the frames multi frame generation makes evenly spaced, each on \
        its own refresh of the display, so motion looks smooth. The game is held a little when it \
        runs ahead.

        Off, frames go out as soon as they are made, as with V-Sync off. That saves a little lag, but \
        motion looks uneven, and since D3DMetal waits for the display, games make fewer real frames.

        Cuvee writes the choice to the settings beside its library, for every D3DMetal bottle of this \
        CrossOver. A bottle that sets CUVEE_MFG_PACING to paced or uncapped itself, in its \
        cxbottle.conf, keeps its own choice, and a line under the switch names it where that goes the \
        other way. Turning Multi frame generation off takes the choice out too.
        """

    static let frameGeneration = """
        Games that offer DLSS Frame Generation in a D3DMetal bottle offer only 2x. With Multi frame \
        generation turned on, games in this CrossOver's D3DMetal bottles may offer 3x and 4x as \
        well, and Cuvee's D3DMetal library makes every frame between two real ones, at 2x too. Games \
        offer 3x and 4x only on an RTX 50 card, so pick the RTX 5090 in GPU identity.

        Its frames take the Apple GPU longer than D3DMetal's own 2x. A game that keeps the GPU busy \
        all the time can show fewer frames at 2x than with the switch off.

        It reaches each bottle with DLSS turned on in CrossOver's settings for it: D3DMetal makes \
        frames between real ones only with DLSS on. Bottles that use DXMT or Wine's own Direct3D \
        cannot use it. A bottle that sets CUVEE_MFG itself, in its cxbottle.conf, keeps its own \
        choice: 1 has it on there, and 0 keeps D3DMetal's own 2x. A line under the switch names the \
        bottles where that goes the other way.

        It needs macOS 26 and the D3DMetal of the newest Game Porting Toolkit 4. Where this \
        CrossOver's D3DMetal is missing or too old, a Game Porting Toolkit install queued in its \
        GPTK row lets the switch turn on in the same Apply.

        Cuvee adds a load command for its own library to CrossOver's ntdll.so, signed again, and \
        puts a second library for D3DMetal beside it. No file of D3DMetal changes, and nothing in a \
        bottle does. Fix ray tracing crashes uses the same libraries, but neither switch needs the \
        other: each has a setting of its own. Both libraries run inside the game, which anti-cheat \
        may object to. The one for D3DMetal works only while a released Cuvee is in the Applications \
        folder.

        Until a change is queued, the switch shows what the files hold now. \(switchPutRight) \
        Turning it off takes its setting out. Each library goes too, unless another switch still \
        uses it.
        """

    static let videoDecoder = """
        Black MP4 videos, and WMV videos and sound that don't play.

        Some games play their videos with a player of their own, which hands the video to Windows' \
        H.264 decoder. CrossOver's decoder, in winegstreamer.dll, does not list NV12, the video \
        format such players need, when it runs on a Mac, and says it can give its frames to \
        Direct3D, in a kind of texture D3DMetal and DXMT cannot make. The video then stays black. \
        Other games' videos or sound are WMV or WMA, which CrossOver has no decoder for.

        With Fix in-game videos turned on, Cuvee changes winegstreamer.dll so the decoder lists \
        NV12 and decodes in memory instead of Direct3D, for every Intel and Arm bottle of this \
        CrossOver. Under DXVK and WineD3D that costs one more copy of each frame. A DLL Cuvee \
        changes is left without CodeWeavers' signature, which no longer covers it. A build Cuvee \
        does not support yet is left as shipped, and a line under the switch names it.

        It also adds Cuvee's own WMV and WMA decoder, built from FFmpeg: one copy in Cuvee's folder \
        in your Library, which every CrossOver with the switch on shares, and a line in this \
        CrossOver's bin/wine that has its GStreamer look there.

        Until a change is queued, the switch shows what the files hold now, and reads on while any part \
        has the change. \(switchPutRight) After Cuvee updates its WMV and WMA decoder, for one, it \
        reads Earlier version. Turning it off puts CrossOver's own files back, as Restore Originals \
        does, and takes the WMV and WMA decoder away once no CrossOver uses it.
        """

    static let dxmtD3D12 = """
        Also installs the build's d3d12.dll, DXMT's Direct3D 12 support, so Direct3D 12 games in DXMT \
        bottles use it. Only some builds include it; for the others this switch is off. DXMT builds it \
        for Intel bottles only, so Arm bottles get none. Until a DXMT change is queued, the switch shows whether Direct3D 12 is installed now; turning it the other \
        way queues DXMT on this runner.

        Restore Original puts back what the runner shipped with.
        """

    /// What installing DXMT does, and what Restore puts back: the runner's
    /// own DXMT where it can, nothing where an earlier tool's build was
    /// replaced, which the row's own note explains.
    static func dxmtInstall(restorable: Bool) -> String {
        let replaces = """
            Replaces the DXMT files inside the runner (lib/dxmt for CrossOver, the dxmt folder and Wine's \
            library folders for Yaagl) with the chosen build. Each runner has its own pick, which starts \
            on the latest release; the badge shows the build the runner has. On a CrossOver that runs \
            Arm bottles, the build's Arm files go in too; a build without them leaves Arm bottles on \
            CrossOver's own DXMT. There the Build picker marks a recent build without Arm files \
            "Intel only", and the Log says why it has none.
            """
        guard restorable else { return replaces }
        return replaces
            + "\n\nThe runner's own files are kept in ~/Library/Application Support/Cuvee before the first install. "
            + "Restore Original puts them back at once, whichever builds were installed since."
    }

    static let dxmtBottle = """
        Copies DXMT's nvapi64.dll and nvngx.dll from a CrossOver with Cuvee's DXMT into the bottle's \
        system32, makes the bottle trust Cuvee's certificate, and turns on DXMT's NVIDIA extension \
        (DXMT_ENABLE_NVEXT=1) unless the bottle sets it itself. Games that look these DLLs up by path \
        then find DXMT's. An Arm bottle gets the Arm DLLs, once that CrossOver's DXMT has them.

        Restore Original puts back what DXMT's copies replaced, leaves GPTK's, and turns the \
        extension off only where Cuvee turned it on.
        """
}
