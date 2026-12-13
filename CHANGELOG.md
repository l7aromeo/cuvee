# Changelog

What changed in each release of Cuvee, newest first. Entries are written in
pull requests, as fragments in [changelog.d](changelog.d/README.md), and
gathered here when a release is prepared.

## [v0.4.0] - 2026-12-14

### Security

- **GPTK and DXMT downloads use post-quantum key exchange (X25519MLKEM768) where the server offers it.** ([#258](https://github.com/l7aromeo/cuvee/pull/258), [#243](https://github.com/l7aromeo/cuvee/issues/243))

### Fixed

- **A kept GPTK image that could not be reused and cannot be removed says so in the Log, so you know what to clear by hand.** ([#276](https://github.com/l7aromeo/cuvee/pull/276), [#272](https://github.com/l7aromeo/cuvee/issues/272))
- **An older kept GPTK image or DXMT build that cannot be removed to keep only the last two says so in the Log, naming the folder to remove by hand.** ([#276](https://github.com/l7aromeo/cuvee/pull/276), [#274](https://github.com/l7aromeo/cuvee/issues/274))
- **Cuvee checks App Management again whenever you come back to it, also after turning it on from macOS's notification or System Settings.** ([#268](https://github.com/l7aromeo/cuvee/pull/268), [#266](https://github.com/l7aromeo/cuvee/issues/266))
- **When macOS ejects the GPTK image during an install, Cuvee says so instead of reporting a failed copy, and a kept image is no longer deleted for it.** ([#252](https://github.com/l7aromeo/cuvee/pull/252), [#261](https://github.com/l7aromeo/cuvee/pull/261), [#251](https://github.com/l7aromeo/cuvee/issues/251))
- **Launcher apps of Arm bottles start with the bottle's variables.** ([#260](https://github.com/l7aromeo/cuvee/pull/260), [#259](https://github.com/l7aromeo/cuvee/issues/259))
- **A launcher that Cuvee 0.3.0 patched shows “Earlier version”, and turning the switch on updates it.** ([#260](https://github.com/l7aromeo/cuvee/pull/260), [#259](https://github.com/l7aromeo/cuvee/issues/259))

### Added

- **Before the first install of a GPTK build, Cuvee shows Apple's licence from its disk image, with Agree and Cancel; agreeing is kept for that build, and Cancel installs nothing.** ([#269](https://github.com/l7aromeo/cuvee/pull/269), [#255](https://github.com/l7aromeo/cuvee/issues/255))

### Changed

- **An update asks the Keychain once, for the key to Cuvee's secrets, instead of once for the Apple sign-in and once for the signing key.** ([#273](https://github.com/l7aromeo/cuvee/pull/273), [#257](https://github.com/l7aromeo/cuvee/issues/257))
- **After a Keychain reset, the next Apply makes a new signing key and moves every bottle that trusted the earlier one to it.** ([#273](https://github.com/l7aromeo/cuvee/pull/273), [#257](https://github.com/l7aromeo/cuvee/issues/257))
- **When Cuvee's secrets can't be read, the Log says why, and the Apple account shows as signed out.** ([#273](https://github.com/l7aromeo/cuvee/pull/273), [#257](https://github.com/l7aromeo/cuvee/issues/257))
- **A GPTK image that cannot be ejected after an install says why in the Log, in diskutil's words.** ([#256](https://github.com/l7aromeo/cuvee/pull/256), [#254](https://github.com/l7aromeo/cuvee/issues/254))

## [v0.3.0] - 2026-12-12

### Fixed

- **GPTK 4.0 beta 4 installs, its D3DMetal given the card in both its Intel and Arm code.** ([#242](https://github.com/l7aromeo/cuvee/pull/242), [#236](https://github.com/l7aromeo/cuvee/issues/236))

### Added

- **Arm bottles get GPTK where their CrossOver's Arm Wine loads D3DMetal, with Apple's CrossArchitecture beside it.** ([#242](https://github.com/l7aromeo/cuvee/pull/242), [#236](https://github.com/l7aromeo/cuvee/issues/236))

### Changed

- **A CrossOver that can't run Arm bottles leaves them off its page, and one line under its bottles names them.** ([#247](https://github.com/l7aromeo/cuvee/pull/247), [#237](https://github.com/l7aromeo/cuvee/issues/237))

## [v0.2.0] - 2026-12-11

### Fixed

- **A bottle shared by several CrossOvers takes the GPTK of the CrossOver whose page it is ticked on, and each page weighs it by that CrossOver's GPTK.** ([#233](https://github.com/l7aromeo/cuvee/pull/233), [#232](https://github.com/l7aromeo/cuvee/issues/232))
- **A bottle shared by several CrossOvers takes the DXMT of the CrossOver whose page it is ticked on, and each page shows that CrossOver's view of it.** ([#231](https://github.com/l7aromeo/cuvee/pull/231), [#230](https://github.com/l7aromeo/cuvee/issues/230))
- **Bottles on DXVK or WineD3D read DXVK and WineD3D, not the raw keys `dxvk` and `wined3d` from the bottle's settings.** ([#225](https://github.com/l7aromeo/cuvee/pull/225), [#223](https://github.com/l7aromeo/cuvee/issues/223))
- **DXMT v0.81 and later releases are offered again, and a newer release Cuvee cannot install is named in the Log instead of passed over without a word.** ([#224](https://github.com/l7aromeo/cuvee/pull/224), [#222](https://github.com/l7aromeo/cuvee/issues/222))
- **On a first launch the window opens at 1040 × 860, tall enough to show a runner's Components.** ([#220](https://github.com/l7aromeo/cuvee/pull/220), [#216](https://github.com/l7aromeo/cuvee/issues/216))
- **Patching no longer writes over a kept file Cuvee does not recognise, which may be another build's original; it refuses and says which file is in the way.** ([#219](https://github.com/l7aromeo/cuvee/pull/219), [#218](https://github.com/l7aromeo/cuvee/issues/218))

### Added

- **Recent DXMT builds bring their Arm files to a CrossOver that runs Arm bottles, and the Build picker marks one without them "Intel only".** ([#229](https://github.com/l7aromeo/cuvee/pull/229), [#228](https://github.com/l7aromeo/cuvee/issues/228))
- **CrossOver Preview 27's Arm bottles get the NVIDIA identity and Cuvee's DXMT, and each bottle says whether it is Intel or Arm.** ([#225](https://github.com/l7aromeo/cuvee/pull/225), [#223](https://github.com/l7aromeo/cuvee/issues/223))
- **A CrossOver's Game compatibility row can start launcher apps with the bottle's variables, so a game double-clicked in CrossOver, or opened from its app in `~/Applications/CrossOver`, keeps settings read only at start, such as `ROSETTA_ADVERTISE_AVX`.** ([#221](https://github.com/l7aromeo/cuvee/pull/221), [#214](https://github.com/l7aromeo/cuvee/issues/214))
- **A CrossOver's Game compatibility row can hide WINELOADER from games, so Horizon Forbidden West keeps DLSS Frame Generation.** ([#217](https://github.com/l7aromeo/cuvee/pull/217), [#213](https://github.com/l7aromeo/cuvee/issues/213))

## [v0.1.0] - 2026-12-06

### Added

- **Cuvee finds CrossOver and each Yaagl edition on this Mac, or one you add by hand, and gives each its own page, where changes are queued, reviewed and applied together and Activity records what every run did.** ([#46](https://github.com/l7aromeo/cuvee/pull/46), [#45](https://github.com/l7aromeo/cuvee/issues/45), [#85](https://github.com/l7aromeo/cuvee/pull/85), [#70](https://github.com/l7aromeo/cuvee/issues/70), [#108](https://github.com/l7aromeo/cuvee/pull/108), [#77](https://github.com/l7aromeo/cuvee/issues/77))
- **The window follows the Mac while it is open: a runner opened or quit, a bottle created or removed, or a runner's files changed by another tool show without Check Again, and a change queued for a runner that is running waits until it quits.** ([#111](https://github.com/l7aromeo/cuvee/pull/111), [#105](https://github.com/l7aromeo/cuvee/issues/105))
- **A run says what it is doing and what it waits for, such as the Keychain; afterwards each change says how it ended: done, left alone and why, cancelled and still queued, or failed, in one sentence with its details behind Details.** ([#84](https://github.com/l7aromeo/cuvee/pull/84), [#73](https://github.com/l7aromeo/cuvee/issues/73), [#98](https://github.com/l7aromeo/cuvee/pull/98), [#88](https://github.com/l7aromeo/cuvee/issues/88))
- **Activity keeps the last 50 runs, each with its log, for the next launch, and Clear Runs deletes them.** ([#143](https://github.com/l7aromeo/cuvee/pull/143), [#131](https://github.com/l7aromeo/cuvee/issues/131))
- **The GPU identity makes Wine itself report an NVIDIA GeForce card with driver 999.99, in its device list, `EnumDisplayDevices` and WMI, as DXGI and NVAPI do, so games that look there offer DLSS; on Yaagl, DXMT's own settings report the same card.** ([#2](https://github.com/l7aromeo/cuvee/pull/2), [#1](https://github.com/l7aromeo/cuvee/issues/1), [8f61883](https://github.com/l7aromeo/cuvee/commit/8f618835875167116f4019dd5c070c3614e98715))
- **Each runner picks the card it reports: the GeForce RTX 4090 unless you pick the RTX 5090, 4070 or 4080. A runner with no pick keeps the card its Wine is already patched as, by Cuvee or by an earlier tool Cuvee recognises.** ([#81](https://github.com/l7aromeo/cuvee/pull/81), [#79](https://github.com/l7aromeo/cuvee/issues/79), [#154](https://github.com/l7aromeo/cuvee/pull/154), [#144](https://github.com/l7aromeo/cuvee/issues/144))
- **CrossOver bottles report that card through D3DMetal or DXMT too, while every CrossOver on this Mac reports the same one, since they share the bottles.** ([#81](https://github.com/l7aromeo/cuvee/pull/81), [#71](https://github.com/l7aromeo/cuvee/issues/71), [#154](https://github.com/l7aromeo/cuvee/pull/154), [#144](https://github.com/l7aromeo/cuvee/issues/144))
- **CrossOver 26.3 is supported: Cuvee patches its Wine, and since the DXMT v0.72 it ships has an NVAPI that names no card, What games are told lists that as left to do, with Cuvee's DXMT as the fix.** ([#153](https://github.com/l7aromeo/cuvee/pull/153), [#132](https://github.com/l7aromeo/cuvee/issues/132), [#154](https://github.com/l7aromeo/cuvee/pull/154), [#144](https://github.com/l7aromeo/cuvee/issues/144))
- **Sign in with your Apple Account on Apple's own page: Cuvee never sees the password, keeps only the session's cookies, in your Keychain, and never names one in its Log.** ([#20](https://github.com/l7aromeo/cuvee/pull/20), [#32](https://github.com/l7aromeo/cuvee/pull/32), [#69](https://github.com/l7aromeo/cuvee/pull/69), [#66](https://github.com/l7aromeo/cuvee/issues/66), [#166](https://github.com/l7aromeo/cuvee/pull/166), [#163](https://github.com/l7aromeo/cuvee/issues/163))
- **Cuvee lists Apple's Game Porting Toolkit versions from 3.0 on, betas included, downloads the one each runner picks from Apple, starting on the newest, and installs its D3DMetal into CrossOver; D3DMetal 3.0 and 4.0 beta 3 both get the GPU identity.** ([#24](https://github.com/l7aromeo/cuvee/pull/24), [#23](https://github.com/l7aromeo/cuvee/issues/23), [#32](https://github.com/l7aromeo/cuvee/pull/32), [#31](https://github.com/l7aromeo/cuvee/issues/31), [#108](https://github.com/l7aromeo/cuvee/pull/108), [#77](https://github.com/l7aromeo/cuvee/issues/77), [#145](https://github.com/l7aromeo/cuvee/pull/145), [#130](https://github.com/l7aromeo/cuvee/issues/130))
- **D3DMetal bottles get GPTK's `nvapi64.dll` and `nvngx.dll`, signed by a certificate of Cuvee's own that the bottle is set to trust, and DLSS turned on as CrossOver's own setting does it, on macOS 26 or later; a bottle can take them from a CrossOver that already has Cuvee's GPTK, with no download and no Apple sign-in.** ([#26](https://github.com/l7aromeo/cuvee/pull/26), [#25](https://github.com/l7aromeo/cuvee/issues/25), [#118](https://github.com/l7aromeo/cuvee/pull/118), [#112](https://github.com/l7aromeo/cuvee/issues/112), [#136](https://github.com/l7aromeo/cuvee/pull/136), [#119](https://github.com/l7aromeo/cuvee/issues/119), [#145](https://github.com/l7aromeo/cuvee/pull/145), [#130](https://github.com/l7aromeo/cuvee/issues/130))
- **Cuvee installs a DXMT release, or a recent build of DXMT's main branch, into CrossOver or Yaagl, with an NVAPI that reports the runner's card, and says Partly done, with the reason, for a build whose NVAPI it cannot patch; the picker starts on the newest release, or on Choose a build when the runner's build is no longer listed, and no GitHub sign-in is needed.** ([#38](https://github.com/l7aromeo/cuvee/pull/38), [#37](https://github.com/l7aromeo/cuvee/issues/37), [#44](https://github.com/l7aromeo/cuvee/pull/44), [#43](https://github.com/l7aromeo/cuvee/issues/43), [#97](https://github.com/l7aromeo/cuvee/pull/97), [#94](https://github.com/l7aromeo/cuvee/issues/94), [#108](https://github.com/l7aromeo/cuvee/pull/108), [#77](https://github.com/l7aromeo/cuvee/issues/77), [#177](https://github.com/l7aromeo/cuvee/pull/177), [#162](https://github.com/l7aromeo/cuvee/issues/162), [#199](https://github.com/l7aromeo/cuvee/pull/199), [#196](https://github.com/l7aromeo/cuvee/issues/196))
- **On CrossOver, DXMT's Direct3D 12 is installed too when you switch it on; VoiceOver names the switch and, while it is held, says why.** ([#44](https://github.com/l7aromeo/cuvee/pull/44), [#43](https://github.com/l7aromeo/cuvee/issues/43), [#184](https://github.com/l7aromeo/cuvee/pull/184), [#172](https://github.com/l7aromeo/cuvee/issues/172))
- **DXMT bottles get DXMT's NVIDIA DLLs and its NVIDIA extension, from a new build or from a CrossOver that already has Cuvee's DXMT; when CrossOver puts its own DLLs back over a GPTK or DXMT bottle's copies, the row says which and how to copy Cuvee's again.** ([#59](https://github.com/l7aromeo/cuvee/pull/59), [#58](https://github.com/l7aromeo/cuvee/issues/58), [#138](https://github.com/l7aromeo/cuvee/pull/138), [#137](https://github.com/l7aromeo/cuvee/issues/137), [#177](https://github.com/l7aromeo/cuvee/pull/177), [#160](https://github.com/l7aromeo/cuvee/issues/160))
- **Picking another card brings Cuvee's DXMT along: the runner's DXMT and its DXMT bottles' copies are queued to tell the new card in the same Apply.** ([#139](https://github.com/l7aromeo/cuvee/pull/139), [#113](https://github.com/l7aromeo/cuvee/issues/113))
- **Cuvee keeps the last two GPTK and the last two DXMT downloads and checks each again before using it, so installing one again downloads nothing; Activity shows the space they take, with Clear Downloads.** ([#99](https://github.com/l7aromeo/cuvee/pull/99), [#95](https://github.com/l7aromeo/cuvee/issues/95))
- **What games are told shows, for each runner and bottle, the card and driver that Wine, DXGI and NVAPI tell games, each driver as NVIDIA writes it, judged against the card picked for the runner, and lists what is left to do, with a button for each fix Cuvee can make; a runner Cuvee has not changed keeps a grey dot, though as shipped its games are told the Apple GPU.** ([#48](https://github.com/l7aromeo/cuvee/pull/48), [#47](https://github.com/l7aromeo/cuvee/issues/47), [#81](https://github.com/l7aromeo/cuvee/pull/81), [#78](https://github.com/l7aromeo/cuvee/issues/78), [#97](https://github.com/l7aromeo/cuvee/pull/97), [#89](https://github.com/l7aromeo/cuvee/issues/89), [#154](https://github.com/l7aromeo/cuvee/pull/154), [#144](https://github.com/l7aromeo/cuvee/issues/144), [#177](https://github.com/l7aromeo/cuvee/pull/177), [#161](https://github.com/l7aromeo/cuvee/issues/161))
- **Restore Originals puts back the files Cuvee changed, each only onto the build it came from, and a patched row can be applied again from scratch.** ([#42](https://github.com/l7aromeo/cuvee/pull/42), [#41](https://github.com/l7aromeo/cuvee/issues/41), [#84](https://github.com/l7aromeo/cuvee/pull/84), [#73](https://github.com/l7aromeo/cuvee/issues/73))
- **Cuvee leaves alone any file it does not recognise exactly, and says in one plain line what it left as shipped; it does not start while a runner or one of its Windows processes is running, and Wine processes left by a removed CrossOver are listed with a Force Quit button.** ([#52](https://github.com/l7aromeo/cuvee/pull/52), [#51](https://github.com/l7aromeo/cuvee/issues/51), [#61](https://github.com/l7aromeo/cuvee/pull/61), [#60](https://github.com/l7aromeo/cuvee/issues/60), [#140](https://github.com/l7aromeo/cuvee/pull/140), [#133](https://github.com/l7aromeo/cuvee/issues/133))
- **When macOS needs App Management before Cuvee may change files inside CrossOver, the page says so, opens that setting in System Settings and checks again when you come back, and nothing is changed until then, while what you queued stays queued.** ([#98](https://github.com/l7aromeo/cuvee/pull/98), [#86](https://github.com/l7aromeo/cuvee/issues/86), [#197](https://github.com/l7aromeo/cuvee/pull/197), [#194](https://github.com/l7aromeo/cuvee/issues/194))
- **Cuvee updates itself each time it opens, in whatever folder you put it in, installing only releases signed with its update key; after each update, macOS asks once for each item Cuvee kept in your Keychain whether the new version may use it, and Always Allow covers that version; offline, or run from its disk image, it opens as usual and says why.** ([#50](https://github.com/l7aromeo/cuvee/pull/50), [#49](https://github.com/l7aromeo/cuvee/issues/49), [#57](https://github.com/l7aromeo/cuvee/pull/57), [#56](https://github.com/l7aromeo/cuvee/issues/56), [#204](https://github.com/l7aromeo/cuvee/pull/204), [#201](https://github.com/l7aromeo/cuvee/issues/201), [#209](https://github.com/l7aromeo/cuvee/issues/209))
