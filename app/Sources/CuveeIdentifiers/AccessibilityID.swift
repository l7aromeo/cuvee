/// The accessibility identifiers the window gives the elements its UI tests
/// find, each set by a view and read by a test from here, so the two cannot
/// drift apart. An element a test can find by a label nothing else carries
/// needs none.
///
/// A target of its own, with no dependencies, so the UI test bundle links it
/// without the engine.
public enum AccessibilityID {
    /// What the user agrees to: the points of Cuvee's terms, at the first
    /// start and in the Help menu's window.
    public static let terms = "terms"
    /// A runner page's title. It reads the runner's name, as the sidebar
    /// row that opens the page does.
    public static let runnerPageTitle = "runner-page.title"
    /// A runner page's scroll view, as wide as the page panel.
    public static let runnerPage = "runner-page"
    /// A runner page's content inside its scroll view: as wide as the
    /// scroll view lays it, less a legacy scroller's slot, with the page's
    /// column centred in it. An empty element behind the content, since a
    /// container reports only the union of its children's frames.
    public static let runnerPageContent = "runner-page.content"
    /// Activity's line saying the runs kept from earlier launches could not
    /// be read and were set aside.
    public static let savedRunsProblem = "activity.saved-runs-problem"
    /// The switch at the top of a runner page that turns on everything the
    /// page has.
    public static let everythingSwitch = "runner-page.everything"
    /// The line under that switch: what it turns on, or what is queued.
    public static let everythingLine = "runner-page.everything-line"
    /// The What games are told card at the top of a runner page; each bottle has one
    /// too, without this identifier.
    public static let runnerGamesSee = "runner-page.games-see"
    /// The card of a runner's notes at the page panel's foot.
    public static let runnerNotes = "runner-page.notes"
    /// A runner's Card picker.
    public static let cardPicker = "runner-page.card"
    /// A runner's DXMT build picker. Its label, Build, is the label of
    /// nothing else on the page, but a picker shows no label to find it by.
    public static let dxmtBuildPicker = "runner-page.dxmt-build"
    /// A runner's Direct3D 12 switch. Its label, Direct3D 12, is also the
    /// text of its title beside it, which a search by label finds as well.
    public static let dxmtD3D12Switch = "runner-page.dxmt-d3d12"
    /// A runner's GPU identity, GPTK and DXMT switches. Each is also found by
    /// its label, which its title beside it reads too.
    public static let identitySwitch = "runner-page.identity"
    public static let gptkSwitch = "runner-page.gptk"
    public static let dxmtSwitch = "runner-page.dxmt"
    /// A bottle's GPTK and DXMT switches: one of each for every bottle of
    /// that backend.
    public static let bottleGPTKSwitch = "runner-page.bottle-gptk"
    public static let bottleDXMTSwitch = "runner-page.bottle-dxmt"
    /// The button in a row's info that does the row again from scratch.
    public static let rowAgain = "runner-page.row-again"
    /// A CrossOver's Fixes and features row in its Components card,
    /// holding everything the row shows. The rows with a switch of their own
    /// have no such container, which would be found as a second switch of
    /// the same name.
    public static let fixesAndFeaturesRow = "runner-page.fixes-and-features"
    /// A CrossOver's switch that hides WINELOADER from games, in its Fixes and
    /// features row.
    public static let wineloaderSwitch = "runner-page.wineloader"
    /// That switch's badge: what the engine read from disk.
    public static let wineloaderBadge = "runner-page.wineloader-badge"
    /// The line under that switch: the queued change, how the last run
    /// ended or why it cannot be turned.
    public static let wineloaderLine = "runner-page.wineloader-line"
    /// A CrossOver's switch that starts its launcher apps with the bottle's
    /// variables, in its Fixes and features row.
    public static let launcherEnvSwitch = "runner-page.launcher-env"
    /// That switch's badge: what the engine read from disk.
    public static let launcherEnvBadge = "runner-page.launcher-env-badge"
    /// The line under that switch.
    public static let launcherEnvLine = "runner-page.launcher-env-line"
    /// A CrossOver's switch that fills in the CPU features Rosetta lacks,
    /// in its Fixes and features row.
    public static let cpuFeaturesSwitch = "runner-page.cpu-features"
    /// That switch's badge: what the engine read from disk.
    public static let cpuFeaturesBadge = "runner-page.cpu-features-badge"
    /// The line under that switch.
    public static let cpuFeaturesLine = "runner-page.cpu-features-line"
    /// A CrossOver's switch that fixes in-game videos, in its Fixes and
    /// features row.
    public static let videoDecoderSwitch = "runner-page.video-decoder"
    /// That switch's badge: what the engine read from disk.
    public static let videoDecoderBadge = "runner-page.video-decoder-badge"
    /// The line under that switch.
    public static let videoDecoderLine = "runner-page.video-decoder-line"
    /// A CrossOver's switch that keeps more compiled shaders, in its Fixes and
    /// features row.
    public static let shaderCacheSwitch = "runner-page.shader-cache"
    /// That switch's badge: what the engine read from disk.
    public static let shaderCacheBadge = "runner-page.shader-cache-badge"
    /// The line under that switch.
    public static let shaderCacheLine = "runner-page.shader-cache-line"
    /// The size under that switch, shown while it is on.
    public static let shaderCacheSize = "runner-page.shader-cache-size"
    /// A warning under that switch: no effect any more, or little space.
    public static let shaderCacheWarning = "runner-page.shader-cache-warning"
    /// A CrossOver's switch that fixes ray tracing crashes, in its Fixes and
    /// features row.
    public static let rayTracingSwitch = "runner-page.ray-tracing"
    /// That switch's badge: what the engine read from disk.
    public static let rayTracingBadge = "runner-page.ray-tracing-badge"
    /// The line under that switch.
    public static let rayTracingLine = "runner-page.ray-tracing-line"
    /// The warning under that switch: no effect any more.
    public static let rayTracingWarning = "runner-page.ray-tracing-warning"
    /// A CrossOver's switch for multi frame generation, in its Fixes and
    /// features row.
    public static let frameGenerationSwitch = "runner-page.frame-generation"
    /// That switch's badge: what the engine read from disk.
    public static let frameGenerationBadge = "runner-page.frame-generation-badge"
    /// The line under that switch.
    public static let frameGenerationLine = "runner-page.frame-generation-line"
    /// The warning under that switch: no effect any more, or none on this Mac.
    public static let frameGenerationWarning = "runner-page.frame-generation-warning"
    /// A note under that switch: the card games need for 3x and 4x, or DLSS.
    public static let frameGenerationNote = "runner-page.frame-generation-note"
    /// The button beside a switch's badge where its patch is in place but not
    /// whole, not this version's or not what is picked.
    public static let switchUpdate = "runner-page.switch-update"
    /// The line under a Fixes and features switch naming a file of a build
    /// Cuvee does not support, which the switch leaves as shipped.
    public static let switchLeftAsShipped = "runner-page.switch-left-as-shipped"
    /// The chips under each Fixes and features switch, saying which kinds
    /// of bottle and which graphics layer it reaches: one group per switch.
    public static let wineloaderReach = "runner-page.wineloader-reach"
    public static let launcherEnvReach = "runner-page.launcher-env-reach"
    public static let cpuFeaturesReach = "runner-page.cpu-features-reach"
    public static let videoDecoderReach = "runner-page.video-decoder-reach"
    public static let shaderCacheReach = "runner-page.shader-cache-reach"
    public static let rayTracingReach = "runner-page.ray-tracing-reach"
    public static let frameGenerationReach = "runner-page.frame-generation-reach"
    /// The switch under multi frame generation that paces its frames.
    public static let framePacingSwitch = "runner-page.frame-pacing"
    public static let framePacingBadge = "runner-page.frame-pacing-badge"
    public static let framePacingLine = "runner-page.frame-pacing-line"
    public static let framePacingReach = "runner-page.frame-pacing-reach"
    /// What off means, under the pacing switch while it is off.
    public static let framePacingNote = "runner-page.frame-pacing-note"
}
