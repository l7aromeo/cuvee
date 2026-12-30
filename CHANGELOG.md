# Changelog

What changed in each release of Cuvee, newest first. Entries are written in
pull requests, as fragments in [changelog.d](changelog.d/README.md), and
gathered here when a release is prepared.

## [v0.4.0] - 2026-12-14

### Security

- **GPTK and DXMT downloads use post-quantum key exchange (X25519MLKEM768) where the server offers it.** ([2340884](https://github.com/l7aromeo/cuvee/commit/2340884e42052a0f4c922cd892e7e12f41727aaf))

### Fixed

- **A kept GPTK image that could not be reused and cannot be removed says so in the Log, so you know what to clear by hand.** ([5b7e32c](https://github.com/l7aromeo/cuvee/commit/5b7e32c9e0065e4952e12a91ae3d42623a97531f))
- **An older kept GPTK image or DXMT build that cannot be removed to keep only the last two says so in the Log, naming the folder to remove by hand.** ([5b7e32c](https://github.com/l7aromeo/cuvee/commit/5b7e32c9e0065e4952e12a91ae3d42623a97531f))
- **Cuvee checks App Management again whenever you come back to it, also after turning it on from macOS's notification or System Settings.** ([711365b](https://github.com/l7aromeo/cuvee/commit/711365b8b9ae407caa332bb47d1d65b0cfbdf9d5))
- **When macOS ejects the GPTK image during an install, Cuvee says so instead of reporting a failed copy, and a kept image is no longer deleted for it.** ([5335d9a](https://github.com/l7aromeo/cuvee/commit/5335d9a0293895e0715dcb3ccca9d95267bbde06), [371d1f4](https://github.com/l7aromeo/cuvee/commit/371d1f4a33a2a843f536f948cf2fe21f2b95bfb9))
- **Launcher apps of Arm bottles start with the bottle's variables.** ([1ff78b6](https://github.com/l7aromeo/cuvee/commit/1ff78b6471d0aa77b191ede7dd995339c9af0857))
- **A launcher that Cuvee 0.3.0 patched shows “Earlier version”, and turning the switch on updates it.** ([1ff78b6](https://github.com/l7aromeo/cuvee/commit/1ff78b6471d0aa77b191ede7dd995339c9af0857))

### Added

- **Before the first install of a GPTK build, Cuvee shows Apple's licence from its disk image, with Agree and Cancel; agreeing is kept for that build, and Cancel installs nothing.** ([8ca556f](https://github.com/l7aromeo/cuvee/commit/8ca556fe434f987af40292cc1cd252db3158c31b))

### Changed

- **An update asks the Keychain once, for the key to Cuvee's secrets, instead of once for the Apple sign-in and once for the signing key.** ([0a224c8](https://github.com/l7aromeo/cuvee/commit/0a224c8004251d8b8623d85fd5ac30645bc9b041))
- **After a Keychain reset, the next Apply makes a new signing key and moves every bottle that trusted the earlier one to it.** ([0a224c8](https://github.com/l7aromeo/cuvee/commit/0a224c8004251d8b8623d85fd5ac30645bc9b041))
- **When Cuvee's secrets can't be read, the Log says why, and the Apple account shows as signed out.** ([0a224c8](https://github.com/l7aromeo/cuvee/commit/0a224c8004251d8b8623d85fd5ac30645bc9b041))
- **A GPTK image that cannot be ejected after an install says why in the Log, in diskutil's words.** ([1a01c0b](https://github.com/l7aromeo/cuvee/commit/1a01c0b4627dbf3b5a02c59dc75da8b9d715d71d))

## [v0.3.0] - 2026-12-12

### Fixed

- **GPTK 4.0 beta 4 installs, its D3DMetal given the card in both its Intel and Arm code.** ([1bf2c79](https://github.com/l7aromeo/cuvee/commit/1bf2c795438b1c82ff8d3d196cd963de23e1ba4c))

### Added

- **Arm bottles get GPTK where their CrossOver's Arm Wine loads D3DMetal, with Apple's CrossArchitecture beside it.** ([1bf2c79](https://github.com/l7aromeo/cuvee/commit/1bf2c795438b1c82ff8d3d196cd963de23e1ba4c))

### Changed

- **A CrossOver that can't run Arm bottles leaves them off its page, and one line under its bottles names them.** ([9d9473f](https://github.com/l7aromeo/cuvee/commit/9d9473f04d274db3693e115c52130773e2942d7c))

## [v0.2.0] - 2026-12-11

### Fixed

- **A bottle shared by several CrossOvers takes the GPTK of the CrossOver whose page it is ticked on, and each page weighs it by that CrossOver's GPTK.** ([9026a40](https://github.com/l7aromeo/cuvee/commit/9026a40f0eda24c16aa2848914bf24cc7e0af419))
- **A bottle shared by several CrossOvers takes the DXMT of the CrossOver whose page it is ticked on, and each page shows that CrossOver's view of it.** ([5213aac](https://github.com/l7aromeo/cuvee/commit/5213aac5dcd709418ae94efac71dc27dac8f1bfa))
- **Bottles on DXVK or WineD3D read DXVK and WineD3D, not the raw keys `dxvk` and `wined3d` from the bottle's settings.** ([940c49f](https://github.com/l7aromeo/cuvee/commit/940c49fc3432e8ea3bbcfb62774bd6df2dc67301))
- **DXMT v0.81 and later releases are offered again, and a newer release Cuvee cannot install is named in the Log instead of passed over without a word.** ([89d9888](https://github.com/l7aromeo/cuvee/commit/89d9888363a49fa10c05a74fbcd78774fa614bac))
- **On a first launch the window opens at 1040 × 860, tall enough to show a runner's Components.** ([e501b2d](https://github.com/l7aromeo/cuvee/commit/e501b2d7d0515e7f4cac7c5ebaa519bb79c5ca59))
- **Patching no longer writes over a kept file Cuvee does not recognise, which may be another build's original; it refuses and says which file is in the way.** ([9709887](https://github.com/l7aromeo/cuvee/commit/9709887df9330def4343e7cdde2b99a736b24566))

### Added

- **Recent DXMT builds bring their Arm files to a CrossOver that runs Arm bottles, and the Build picker marks one without them "Intel only".** ([41f4b13](https://github.com/l7aromeo/cuvee/commit/41f4b13a916bc02806ba452841b5414504ed469c))
- **CrossOver Preview 27's Arm bottles get the NVIDIA identity and Cuvee's DXMT, and each bottle says whether it is Intel or Arm.** ([940c49f](https://github.com/l7aromeo/cuvee/commit/940c49fc3432e8ea3bbcfb62774bd6df2dc67301))
- **A CrossOver's Game compatibility row can start launcher apps with the bottle's variables, so a game double-clicked in CrossOver, or opened from its app in `~/Applications/CrossOver`, keeps settings read only at start, such as `ROSETTA_ADVERTISE_AVX`.** ([badd955](https://github.com/l7aromeo/cuvee/commit/badd955648249da1a48ed9c038a004cf0dbaba80))
- **A CrossOver's Game compatibility row can hide WINELOADER from games, so Horizon Forbidden West keeps DLSS Frame Generation.** ([155505c](https://github.com/l7aromeo/cuvee/commit/155505cc837ca7041895b449ccedd9509b955da7))

## [v0.1.0] - 2026-12-06

### Added

- **Cuvee finds CrossOver and each Yaagl edition on this Mac, or one you add by hand, and gives each its own page, where changes are queued, reviewed and applied together and Activity records what every run did.** ([a53865d](https://github.com/l7aromeo/cuvee/commit/a53865dc463f3291a596cc80692ab77cc954a70b), [7776ba9](https://github.com/l7aromeo/cuvee/commit/7776ba9627cef3c2e9c1f5818e4a217eb7495d06), [2c88b03](https://github.com/l7aromeo/cuvee/commit/2c88b033faf32dac2208a83988419b1b26c8cacb))
- **The window follows the Mac while it is open: a runner opened or quit, a bottle created or removed, or a runner's files changed by another tool show without Check Again, and a change queued for a runner that is running waits until it quits.** ([27d636d](https://github.com/l7aromeo/cuvee/commit/27d636d7638ca483144b734ece5c3996c4968985))
- **A run says what it is doing and what it waits for, such as the Keychain; afterwards each change says how it ended: done, left alone and why, cancelled and still queued, or failed, in one sentence with its details behind Details.** ([49eddcd](https://github.com/l7aromeo/cuvee/commit/49eddcd3958ebd37d28eca0445fc58ea7de8590b), [d88c644](https://github.com/l7aromeo/cuvee/commit/d88c644e440113dbae6f4d9c51ff607f3334502a))
- **Activity keeps the last 50 runs, each with its log, for the next launch, and Clear Runs deletes them.** ([9057b66](https://github.com/l7aromeo/cuvee/commit/9057b6666cfbc098ce792a9a867f0f212168d35e))
- **The GPU identity makes Wine itself report an NVIDIA GeForce card with driver 999.99, in its device list, `EnumDisplayDevices` and WMI, as DXGI and NVAPI do, so games that look there offer DLSS; on Yaagl, DXMT's own settings report the same card.** ([445c1e3](https://github.com/l7aromeo/cuvee/commit/445c1e335b783aeb5460ded437cf2cfef4bfb5d2), [8f61883](https://github.com/l7aromeo/cuvee/commit/8f618835875167116f4019dd5c070c3614e98715))
- **Each runner picks the card it reports: the GeForce RTX 4090 unless you pick the RTX 5090, 4070 or 4080. A runner with no pick keeps the card its Wine is already patched as, by Cuvee or by an earlier tool Cuvee recognises.** ([d5d05f4](https://github.com/l7aromeo/cuvee/commit/d5d05f447ad4607695e9af7593cb695a65a374c7), [f54400f](https://github.com/l7aromeo/cuvee/commit/f54400f4570324171251f8b1ad3d60c601f6368b))
- **CrossOver bottles report that card through D3DMetal or DXMT too, while every CrossOver on this Mac reports the same one, since they share the bottles.** ([d5d05f4](https://github.com/l7aromeo/cuvee/commit/d5d05f447ad4607695e9af7593cb695a65a374c7), [f54400f](https://github.com/l7aromeo/cuvee/commit/f54400f4570324171251f8b1ad3d60c601f6368b))
- **CrossOver 26.3 is supported: Cuvee patches its Wine, and since the DXMT v0.72 it ships has an NVAPI that names no card, What games are told lists that as left to do, with Cuvee's DXMT as the fix.** ([58a30e3](https://github.com/l7aromeo/cuvee/commit/58a30e3ffd50618038c11c7fb3668f69fe9a4151), [f54400f](https://github.com/l7aromeo/cuvee/commit/f54400f4570324171251f8b1ad3d60c601f6368b))
- **Sign in with your Apple Account on Apple's own page: Cuvee never sees the password, keeps only the session's cookies, in your Keychain, and never names one in its Log.** ([be6750b](https://github.com/l7aromeo/cuvee/commit/be6750ba39ae87508129f6b912a8e50484a4d099), [c03b541](https://github.com/l7aromeo/cuvee/commit/c03b5411972b4b0b16c34409379be4ae8bbe00e5), [e214646](https://github.com/l7aromeo/cuvee/commit/e214646229cb7244ba8b5f746fc741ea90c051a5), [cf7431e](https://github.com/l7aromeo/cuvee/commit/cf7431e16fafeccf5461e0de61efe774a6773d91))
- **Cuvee lists Apple's Game Porting Toolkit versions from 3.0 on, betas included, downloads the one each runner picks from Apple, starting on the newest, and installs its D3DMetal into CrossOver; D3DMetal 3.0 and 4.0 beta 3 both get the GPU identity.** ([2c52b7a](https://github.com/l7aromeo/cuvee/commit/2c52b7a68485a960f5b835574a03ec9ceec21206), [c03b541](https://github.com/l7aromeo/cuvee/commit/c03b5411972b4b0b16c34409379be4ae8bbe00e5), [2c88b03](https://github.com/l7aromeo/cuvee/commit/2c88b033faf32dac2208a83988419b1b26c8cacb), [dcc4e74](https://github.com/l7aromeo/cuvee/commit/dcc4e7457ef8fdcf0387290fb2f84c5bccb66462))
- **D3DMetal bottles get GPTK's `nvapi64.dll` and `nvngx.dll`, signed by a certificate of Cuvee's own that the bottle is set to trust, and DLSS turned on as CrossOver's own setting does it, on macOS 26 or later; a bottle can take them from a CrossOver that already has Cuvee's GPTK, with no download and no Apple sign-in.** ([2115437](https://github.com/l7aromeo/cuvee/commit/21154378a4c034da587ae90a6b76c1509a9d5f0c), [79b5bcb](https://github.com/l7aromeo/cuvee/commit/79b5bcb64144733a50a9ff92a19cf23b24d03d46), [b4f798d](https://github.com/l7aromeo/cuvee/commit/b4f798d1de8db3d6095d42ec7374d248b7422ef7), [dcc4e74](https://github.com/l7aromeo/cuvee/commit/dcc4e7457ef8fdcf0387290fb2f84c5bccb66462))
- **Cuvee installs a DXMT release, or a recent build of DXMT's main branch, into CrossOver or Yaagl, with an NVAPI that reports the runner's card, and says Partly done, with the reason, for a build whose NVAPI it cannot patch; the picker starts on the newest release, or on Choose a build when the runner's build is no longer listed, and no GitHub sign-in is needed.** ([bdafb21](https://github.com/l7aromeo/cuvee/commit/bdafb2102cbc32ef50d90229093c89e2f489eb29), [58c7450](https://github.com/l7aromeo/cuvee/commit/58c7450a855b7b5e6c7f927cedf1832f77af4942), [9dadfa2](https://github.com/l7aromeo/cuvee/commit/9dadfa2cebcc9b828bf57c6006205b93e3226b2c), [2c88b03](https://github.com/l7aromeo/cuvee/commit/2c88b033faf32dac2208a83988419b1b26c8cacb), [5db1716](https://github.com/l7aromeo/cuvee/commit/5db17161aece6bdc4aae22641df0f1f8158094c7), [a2b24a7](https://github.com/l7aromeo/cuvee/commit/a2b24a74fd7a0693ca95ffe77c3d5135d928c84b))
- **On CrossOver, DXMT's Direct3D 12 is installed too when you switch it on; VoiceOver names the switch and, while it is held, says why.** ([58c7450](https://github.com/l7aromeo/cuvee/commit/58c7450a855b7b5e6c7f927cedf1832f77af4942), [f1f5ebc](https://github.com/l7aromeo/cuvee/commit/f1f5ebc2f069a4e1d7b19a60f7dfd744b0624ec8))
- **DXMT bottles get DXMT's NVIDIA DLLs and its NVIDIA extension, from a new build or from a CrossOver that already has Cuvee's DXMT; when CrossOver puts its own DLLs back over a GPTK or DXMT bottle's copies, the row says which and how to copy Cuvee's again.** ([85767d4](https://github.com/l7aromeo/cuvee/commit/85767d4f67c620bcbcc43dba8900c4ceb78ed268), [afd30e6](https://github.com/l7aromeo/cuvee/commit/afd30e6af3648706c6d3ce948b64fd2cb5d28237), [5db1716](https://github.com/l7aromeo/cuvee/commit/5db17161aece6bdc4aae22641df0f1f8158094c7))
- **Picking another card brings Cuvee's DXMT along: the runner's DXMT and its DXMT bottles' copies are queued to tell the new card in the same Apply.** ([70df2ae](https://github.com/l7aromeo/cuvee/commit/70df2aec6ffd2057fc0c2ab80971190f19ce6424))
- **Cuvee keeps the last two GPTK and the last two DXMT downloads and checks each again before using it, so installing one again downloads nothing; Activity shows the space they take, with Clear Downloads.** ([1d9c419](https://github.com/l7aromeo/cuvee/commit/1d9c419286b0bfe53dcc8ecab429d2bcbcf80747))
- **What games are told shows, for each runner and bottle, the card and driver that Wine, DXGI and NVAPI tell games, each driver as NVIDIA writes it, judged against the card picked for the runner, and lists what is left to do, with a button for each fix Cuvee can make; a runner Cuvee has not changed keeps a grey dot, though as shipped its games are told the Apple GPU.** ([27316c9](https://github.com/l7aromeo/cuvee/commit/27316c95303b816bc5b553ba8d6d29721262b01f), [d5d05f4](https://github.com/l7aromeo/cuvee/commit/d5d05f447ad4607695e9af7593cb695a65a374c7), [9dadfa2](https://github.com/l7aromeo/cuvee/commit/9dadfa2cebcc9b828bf57c6006205b93e3226b2c), [f54400f](https://github.com/l7aromeo/cuvee/commit/f54400f4570324171251f8b1ad3d60c601f6368b), [5db1716](https://github.com/l7aromeo/cuvee/commit/5db17161aece6bdc4aae22641df0f1f8158094c7))
- **Restore Originals puts back the files Cuvee changed, each only onto the build it came from, and a patched row can be applied again from scratch.** ([46fffa3](https://github.com/l7aromeo/cuvee/commit/46fffa3b19ea7f436ac896f5afba15e75f84ec7c), [49eddcd](https://github.com/l7aromeo/cuvee/commit/49eddcd3958ebd37d28eca0445fc58ea7de8590b))
- **Cuvee leaves alone any file it does not recognise exactly, and says in one plain line what it left as shipped; it does not start while a runner or one of its Windows processes is running, and Wine processes left by a removed CrossOver are listed with a Force Quit button.** ([fde7977](https://github.com/l7aromeo/cuvee/commit/fde79773d3d33e86033a5f5646aeb85d7468758e), [1c224af](https://github.com/l7aromeo/cuvee/commit/1c224af5cc58a4c6a8c08dc6ebda1804494183a1), [e6c8497](https://github.com/l7aromeo/cuvee/commit/e6c8497c4fe2d392e6e7614d7d7c2ace47997b68))
- **When macOS needs App Management before Cuvee may change files inside CrossOver, the page says so, opens that setting in System Settings and checks again when you come back, and nothing is changed until then, while what you queued stays queued.** ([d88c644](https://github.com/l7aromeo/cuvee/commit/d88c644e440113dbae6f4d9c51ff607f3334502a), [d812b79](https://github.com/l7aromeo/cuvee/commit/d812b798dd6799e91b316765c2f75b9823578eb2))
- **Cuvee updates itself each time it opens, in whatever folder you put it in, installing only releases signed with its update key; after each update, macOS asks once for each item Cuvee kept in your Keychain whether the new version may use it, and Always Allow covers that version; offline, or run from its disk image, it opens as usual and says why.** ([3687a10](https://github.com/l7aromeo/cuvee/commit/3687a102126a59348a55eb43db2acef17ccf6c9d), [994f9d5](https://github.com/l7aromeo/cuvee/commit/994f9d51d8b5719075634c52c58933734b68c8d9), [85f0531](https://github.com/l7aromeo/cuvee/commit/85f0531b7d2108f83c1fda7de5af83942e95461b))
