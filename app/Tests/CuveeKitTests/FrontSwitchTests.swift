import Foundation
import Testing

@testable import CuveeKit

// What the switches in front of D3DMetal, Fix ray tracing crashes and Multi
// frame generation, do alike: which kinds of bottle they reach, what the row
// says where they reach one or none, that a GPTK install in the same Apply
// lets them turn on, and that neither needs or changes the other.

private let preview = FrontDisk.preview
private let sections: [PatchSection] = [.rayTracing, .frameGeneration]

/// `section`'s switch as the engine found it.
private func found(
    _ section: PatchSection, _ state: PatchState, _ intel: RayTracing.Cover = .covered,
    _ arm: RayTracing.Cover = .covered
) -> any FrontSwitch {
    section == .rayTracing
        ? RayTracing(state: state, intel: intel, arm: arm) : FrameGeneration(state: state, intel: intel, arm: arm)
}

/// A model that has read `found`, the other switch being off.
@MainActor
private func loaded(
    _ found: any FrontSwitch, hold: LibraryHold? = nil, signedIn: Bool = false, gptkFails: Bool = false,
    licence: PreviewEngine.LicenceAnswer = .none
) async -> (AppModel, FrontDisk) {
    await FrontDisk.loaded(
        rayTracing: found as? RayTracing ?? RayTracing(state: .original),
        frameGeneration: found as? FrameGeneration ?? FrameGeneration(state: .original), hold: hold,
        signedIn: signedIn, gptkFails: gptkFails, licence: licence)
}

@MainActor
private func runner(_ model: AppModel) throws -> Runner {
    try #require(model.runners.first { $0.path == preview })
}

private func job(_ section: PatchSection, on: Bool) -> Job {
    section == .rayTracing
        ? .setRayTracing(runner: preview, on: on) : .setFrameGeneration(runner: preview, on: on)
}

@MainActor
private func jobs(_ model: AppModel) -> [Job] {
    model.plannedJobs().filter { sections.contains(AppModel.section(of: $0)) }
}

/// `line` in `section`'s words: WHAT is what the switch turns on, and NEEDS
/// what it lacks a D3DMetal for.
private func words(_ line: String, _ section: PatchSection) -> String {
    let fix = section == .rayTracing
    return line.replacing("WHAT", with: fix ? "this fix" : "multi frame generation")
        .replacing("NEEDS", with: fix ? "where the crash happens" : "which frame generation needs")
}
private let install = "Queue the newest Game Porting Toolkit 4 in the GPTK row to turn this on."
private let noD3DMetalLine = "This CrossOver has no D3DMetal, NEEDS. \(install)"
private let tooOldLine = "This CrossOver's D3DMetal is too old for WHAT. \(install)"

private let noRoom = RayTracing.Cover.leftOut(.noRoom)
private let unknownFile = RayTracing.Cover.leftOut(.unknownFile(file: "ntdll.so", reason: "it holds no known code"))
private let unknownD3DMetal = RayTracing.Cover.leftOut(
    .unknownD3DMetal(file: "libd3dshared.dylib", reason: "it reads no variables"))
private let noD3DMetal = RayTracing.Cover.leftOut(.noD3DMetal)
private let tooOld = RayTracing.Cover.leftOut(.tooOld)

private let noRoomLine =
    "ntdll.so: not supported yet, left as shipped. It has no room for the library's load command."
private let unknownFileLine = "ntdll.so: not supported yet, left as shipped. It holds no known code."
private let unknownD3DMetalLine = "libd3dshared.dylib: not supported yet, left as shipped. It reads no variables."

// MARK: - Neither needs the other

/// Each turns on and off in every state of the other, which stays as it is.
@Test(arguments: sections, [true, false])
@MainActor func eachTurnsOnAndOffWhateverTheOtherIs(_ section: PatchSection, _ otherOn: Bool) async throws {
    let other = section == .rayTracing ? PatchSection.frameGeneration : .rayTracing
    let state: (PatchSection) -> PatchState = { $0 == other && otherOn ? .patched : .original }
    let (model, disk) = await FrontDisk.loaded(
        rayTracing: RayTracing(state: state(.rayTracing)),
        frameGeneration: FrameGeneration(state: state(.frameGeneration)))
    for on in [true, false] {
        #expect(model.switchHint(section, for: try runner(model)) == nil)
        model.setSwitchShown(on, section, for: try runner(model))
        #expect(jobs(model) == [job(section, on: on)])
        await model.apply()
        #expect(model.results[ResultKey(section, preview)] == .done)
        #expect(model.switchState(section, of: try runner(model)) == (on ? .patched : .original))
        #expect(model.switchState(other, of: try runner(model)) == state(other))
        #expect(model.switchShown(other, for: try runner(model)) == otherOn)
    }
    #expect(disk.ran.withLock { $0 } == [job(section, on: true), job(section, on: false)])
}

// MARK: - Bottles they can't reach

@Test(
    arguments: sections,
    [
        (noD3DMetal, noD3DMetal, noD3DMetalLine), (tooOld, .absent, tooOldLine),
        (unknownD3DMetal, unknownD3DMetal, unknownD3DMetalLine), (noRoom, .absent, noRoomLine),
        (unknownFile, unknownFile, unknownFileLine),
        (
            noRoom, unknownFile,
            "Intel bottles don't get WHAT. \(noRoomLine) Arm bottles don't get WHAT. \(unknownFileLine)"
        ),
    ] as [(RayTracing.Cover, RayTracing.Cover, String)])
func whereItReachesNoBottleOneLineSaysWhy(
    _ section: PatchSection, _ reaches: (intel: RayTracing.Cover, arm: RayTracing.Cover, line: String)
) {
    let found = found(section, .original, reaches.intel, reaches.arm)
    #expect(found.unavailable == words(reaches.line, section))
    #expect(found.leftOutLines.isEmpty)
}

@Test(
    arguments: sections,
    [
        (noRoom, .covered, "Intel", noRoomLine), (.covered, noRoom, "Arm", noRoomLine),
        (.covered, unknownFile, "Arm", unknownFileLine),
    ] as [(RayTracing.Cover, RayTracing.Cover, String, String)])
@MainActor func oneKindItMissesHasItsLineWhileTheSwitchStillTurns(
    _ section: PatchSection, _ missed: (intel: RayTracing.Cover, arm: RayTracing.Cover, kind: String, why: String)
) async throws {
    for state in [PatchState.original, .patched] {
        let (model, _) = await loaded(found(section, state, missed.intel, missed.arm))
        let preview = try runner(model)
        #expect(
            model.switchLeftAsShipped(section, of: preview) == [
                words("\(missed.kind) bottles don't get WHAT. \(missed.why)", section)
            ])
        #expect(model.canChangeSwitch(section, for: preview))
        #expect(model.switchWarnings(section, for: preview).isEmpty)
    }
}

@Test(arguments: sections)
@MainActor func withoutArmWineTheRowSaysNothingOfArm(_ section: PatchSection) async throws {
    let (model, _) = await loaded(found(section, .original, .covered, .absent))
    #expect(model.switchLeftAsShipped(section, of: try runner(model)).isEmpty)
    #expect(model.canChangeSwitch(section, for: try runner(model)))
}

@Test(arguments: sections)
@MainActor func withNoBottleToReachItCannotBeTurnedOn(_ section: PatchSection) async throws {
    let (model, _) = await loaded(found(section, .original, tooOld, tooOld))
    let found = try runner(model)
    #expect(model.switchHint(section, for: found) == words(tooOldLine, section))
    model.setSwitchShown(true, section, for: found)
    #expect(jobs(model).isEmpty)
    #expect(model.switchWarnings(section, for: found).isEmpty)
    #expect(!model.hasRestore(runner: found, in: section))
}

/// Behind and out of reach: its button could not put it right, so that waits
/// and one line says why, while the switch still turns off.
@Test(arguments: sections, [PatchState.partlyPatched, .patchedUnsigned, .patchedEarlierIdentity])
@MainActor func behindWithNoBottleToReachItOnlyTurnsOff(_ section: PatchSection, _ state: PatchState) async throws {
    let (model, _) = await loaded(found(section, state, tooOld, tooOld))
    #expect(model.switchUpdate(section, for: try runner(model))?.hint == words(tooOldLine, section))
    let warned = model.switchWarnings(section, for: try runner(model))
    let held = [model.switchUpdateHeld(section, for: try runner(model))].compactMap { $0 }
    #expect((warned + held).count == 1)
    model.toggleSwitchUpdate(section, for: try runner(model))
    #expect(jobs(model).isEmpty)
    model.setSwitchShown(false, section, for: try runner(model))
    #expect(jobs(model) == [job(section, on: false)])
}

@Test(
    arguments: sections,
    [
        (noD3DMetal, "this CrossOver has no D3DMetal."),
        (tooOld, "this CrossOver's D3DMetal is too old for WHAT."),
        (unknownD3DMetal, "Cuvee doesn't know this CrossOver's D3DMetal."),
        (unknownFile, "Cuvee doesn't know this CrossOver's files."),
        (noRoom, "Cuvee doesn't know this CrossOver's files."),
    ] as [(RayTracing.Cover, String)])
@MainActor func onWithNoBottleToReachItWarnsAndOnlyTurnsOff(
    _ section: PatchSection, _ lost: (cover: RayTracing.Cover, cause: String)
) async throws {
    let warning = words("It has no effect now: \(lost.cause) You can turn it off.", section)
    for arm in [lost.cover, .absent] {
        let (model, _) = await loaded(found(section, .patched, lost.cover, arm))
        #expect(model.switchWarnings(section, for: try runner(model)) == [warning])
        #expect(model.switchShown(section, for: try runner(model)))
        model.setSwitchShown(false, section, for: try runner(model))
        #expect(jobs(model) == [job(section, on: false)])
        model.setSwitchShown(true, section, for: try runner(model))
        #expect(jobs(model).isEmpty)
    }
}

/// Where the library in front of D3DMetal does nothing on this Mac, a switch
/// says so and what to do while it is on, on the disk or queued, and still
/// turns both ways. The next check after Cuvee was moved takes the line away.
@Test(arguments: sections, [LibraryHold.cuveeElsewhere, .noRelease])
@MainActor func whereTheLibraryDoesNothingItSaysWhyWhileItIsOn(
    _ section: PatchSection, _ hold: LibraryHold
) async throws {
    for (state, on) in [(PatchState.original, false), (.patched, true)] {
        let (model, disk) = await loaded(found(section, state), hold: hold)
        #expect(model.switchWarnings(section, for: try runner(model)) == (on ? [hold.warning] : []))
        model.setSwitchShown(!on, section, for: try runner(model))
        #expect(jobs(model) == [job(section, on: !on)])
        #expect(model.switchWarnings(section, for: try runner(model)) == (on ? [] : [hold.warning]))
        model.setSwitchShown(true, section, for: try runner(model))
        disk.hold.withLock { $0 = nil }
        await model.refresh(quietly: true)
        #expect(model.switchShown(section, for: try runner(model)))
        #expect(model.switchWarnings(section, for: try runner(model)).isEmpty)
    }
}

/// One that reaches no bottle any more has both to say.
@Test(arguments: sections)
@MainActor func withNoBottleToReachTheLibrarysLineComesSecond(_ section: PatchSection) async throws {
    let (model, _) = await loaded(found(section, .patched, tooOld, tooOld), hold: .cuveeElsewhere)
    let lost = words(
        "It has no effect now: this CrossOver's D3DMetal is too old for WHAT. You can turn it off.", section)
    #expect(
        model.switchWarnings(section, for: try runner(model)) == [lost, LibraryHold.cuveeElsewhere.warning])
}

@Test func theWayOutDependsOnWhatThisCuveeIs() {
    for kind in [BuildKind.release, .development] {
        #expect(LibraryHold(libraryWorks: true, kind: kind) == nil)
    }
    #expect(LibraryHold(libraryWorks: false, kind: .release) == .cuveeElsewhere)
    #expect(LibraryHold(libraryWorks: false, kind: .development) == .noRelease)
    #expect(
        LibraryHold.cuveeElsewhere.warning
            == "It has no effect until Cuvee.app is in the Applications folder. Move it there, then start the game again."
    )
    #expect(
        LibraryHold.noRelease.warning
            == "It has no effect with this development build alone. Put a released Cuvee.app in the Applications "
            + "folder too, then start the game again.")
}

/// Another D3DMetal, put in while the change waits, can take its reach.
@Test(arguments: sections)
@MainActor func aQueuedChangeIsDroppedWhenItReachesNoBottleAnyMore(_ section: PatchSection) async throws {
    let (model, disk) = await loaded(found(section, .original))
    model.setSwitchShown(true, section, for: try runner(model))
    #expect(jobs(model).count == 1)
    disk.put(found(section, .original, noD3DMetal, noD3DMetal))
    await model.refresh()
    #expect(jobs(model).isEmpty)
    #expect(!model.switchShown(section, for: try runner(model)))
}

/// What the last run did stays on the row until the patch or its reach
/// changes.
@Test(arguments: sections)
@MainActor func theRunsLineGoesOnceTheSwitchLosesItsReach(_ section: PatchSection) async throws {
    let (model, disk) = await loaded(found(section, .original))
    model.setSwitchShown(true, section, for: try runner(model))
    await model.apply()
    await model.refresh()
    #expect(model.results[ResultKey(section, preview)] == .done)
    disk.put(found(section, .patched, tooOld, tooOld))
    await model.refresh()
    #expect(model.results[ResultKey(section, preview)] == nil)
}

@Test(
    arguments: sections,
    [
        (PatchState.missing, "Its ntdll.so was not found."), (.unsupported(reason: "Why not."), "Why not."),
        (.anotherVersion(reason: "Another's."), "Another's."),
    ])
@MainActor func withoutItsFilesItCannotBeTurned(
    _ section: PatchSection, _ held: (state: PatchState, reason: String)
) async throws {
    let (model, _) = await loaded(found(section, held.state))
    #expect(model.switchHint(section, for: try runner(model)) == held.reason)
}

// MARK: - Queued with the GPTK they need

/// Each kind of bottle a switch can't reach yet, for want of a D3DMetal.
private let wantsD3DMetal: [(RayTracing.Cover, RayTracing.Cover)] = [
    (tooOld, tooOld), (noD3DMetal, noD3DMetal), (noD3DMetal, .absent), (tooOld, noD3DMetal),
]

/// A GPTK install queued in the same Apply lets the switch turn on; Apply
/// installs GPTK first, then turns it on, as it then reaches its bottles.
@Test(arguments: sections, wantsD3DMetal)
@MainActor func aQueuedGPTKInstallLetsItTurnOn(
    _ section: PatchSection, _ wants: (intel: RayTracing.Cover, arm: RayTracing.Cover)
) async throws {
    let (model, disk) = await loaded(found(section, .original, wants.intel, wants.arm), signedIn: true)
    model.setSelected(true, preview, in: .gptk)
    let version = try #require(model.chosenGPTKVersion(for: try runner(model))?.version)
    #expect(model.switchHint(section, for: try runner(model)) == nil)
    model.setSwitchShown(true, section, for: try runner(model))
    #expect(
        model.queuedNote(of: preview, in: section)?.hasSuffix(", once GPTK \(version) is installed.") == true)
    let planned = model.plannedJobs().map(AppModel.section(of:))
    let gptk = try #require(planned.firstIndex(of: .gptk))
    #expect(planned.firstIndex(of: section).map { gptk < $0 } == true)
    // The install brings a D3DMetal the switch reaches.
    disk.put(found(section, .original))
    await model.apply()
    #expect(model.results[ResultKey(.gptk, preview)] == .done)
    #expect(model.results[ResultKey(section, preview)] == .done)
}

/// The engine still judges the D3DMetal installed: one that can't take it
/// refuses it with why, and nothing is written.
@Test(arguments: sections)
@MainActor func aGPTKInstalledWhoseD3DMetalCantTakeItEndsWithTheEnginesReason(_ section: PatchSection) async throws {
    let (model, disk) = await loaded(found(section, .original, tooOld, tooOld), signedIn: true)
    model.setSelected(true, preview, in: .gptk)
    model.setSwitchShown(true, section, for: try runner(model))
    await model.apply()
    #expect(model.results[ResultKey(.gptk, preview)] == .done)
    #expect(model.results[ResultKey(section, preview)] == .refused(FrontDisk.engineTooOld))
    #expect(disk.ran.withLock { $0 }.contains(job(section, on: true)))
    #expect(model.switchState(section, of: try runner(model)) == .original)
}

/// With no GPTK install queued, or none that can run, the switch is held
/// and says to queue one.
@Test(arguments: sections, [true, false])
@MainActor func withoutAGPTKInstallQueuedTheSwitchIsHeld(_ section: PatchSection, _ hasSession: Bool) async throws {
    let (model, _) = await loaded(found(section, .original, tooOld, tooOld), signedIn: hasSession)
    // Signed in, none is queued; signed out, one queued can't install.
    if !hasSession { model.setSelected(true, preview, in: .gptk) }
    #expect(model.switchHint(section, for: try runner(model)) == words(tooOldLine, section))
    model.setSwitchShown(true, section, for: try runner(model))
    #expect(jobs(model).isEmpty)
}

/// Where the GPTK install does not finish, the switch waits on it: the
/// engine is never asked, and the row and the Log say why.
@Test(arguments: sections)
@MainActor func whereTheGPTKInstallFailsItWaitsAndSaysSo(_ section: PatchSection) async throws {
    let (model, disk) = await loaded(
        found(section, .original, tooOld, tooOld), signedIn: true, gptkFails: true)
    model.setSelected(true, preview, in: .gptk)
    model.setSwitchShown(true, section, for: try runner(model))
    await model.apply()
    #expect(model.results[ResultKey(.gptk, preview)] == .failed(FrontDisk.downloadBroke))
    #expect(model.results[ResultKey(section, preview)] == .refused(AppModel.waitedOnGPTK))
    #expect(!disk.ran.withLock { $0 }.contains(job(section, on: true)))
    #expect(model.log.contains { $0.text.hasSuffix(AppModel.waitedOnGPTK) })
}

/// Where the run leaves the GPTK install out, as when its licence is not
/// agreed to, the switch waits on it as well.
@Test(arguments: sections)
@MainActor func whereTheRunLeavesTheGPTKInstallOutItWaitsAndSaysSo(_ section: PatchSection) async throws {
    let (model, disk) = await loaded(
        found(section, .original, tooOld, tooOld), signedIn: true, licence: .asks)
    model.setSelected(true, preview, in: .gptk)
    model.setSwitchShown(true, section, for: try runner(model))
    await model.apply()
    await model.answerGPTKLicence(agreed: false, to: try #require(model.gptkLicenceQuestion))
    #expect(model.results[ResultKey(.gptk, preview)] == nil)
    #expect(model.results[ResultKey(section, preview)] == .refused(AppModel.waitedOnGPTK))
    #expect(!disk.ran.withLock { $0 }.contains(job(section, on: true)))
}

/// A GPTK install an earlier run finished is not this run's: where this
/// run leaves its own out, the switch still waits.
@Test(arguments: sections)
@MainActor func aGPTKInstallOfAnEarlierRunDoesNotCountForThisOne(_ section: PatchSection) async throws {
    let (model, disk) = await loaded(
        found(section, .original, tooOld, tooOld), signedIn: true, licence: .asks)
    model.setSelected(true, preview, in: .gptk)
    await model.apply()
    await model.answerGPTKLicence(agreed: true, to: try #require(model.gptkLicenceQuestion))
    #expect(model.results[ResultKey(.gptk, preview)] == .done)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: try runner(model))
    model.setSwitchShown(true, section, for: try runner(model))
    await model.apply()
    await model.answerGPTKLicence(agreed: false, to: try #require(model.gptkLicenceQuestion))
    #expect(model.results[ResultKey(section, preview)] == .refused(AppModel.waitedOnGPTK))
    #expect(!disk.ran.withLock { $0 }.contains(job(section, on: true)))
}

/// Taking the GPTK install out of the queue takes the switch out with it
/// and holds it again.
@Test(arguments: sections)
@MainActor func theSwitchLeavesTheQueueWithTheGPTKInstallItWaitedOn(_ section: PatchSection) async throws {
    let (model, _) = await loaded(found(section, .original, tooOld, tooOld), signedIn: true)
    model.setSelected(true, preview, in: .gptk)
    model.setSwitchShown(true, section, for: try runner(model))
    #expect(jobs(model).count == 1)
    model.setSelected(false, preview, in: .gptk)
    #expect(jobs(model).isEmpty)
    #expect(!model.switchShown(section, for: try runner(model)))
    #expect(model.switchHint(section, for: try runner(model)) == words(tooOldLine, section))
}

/// A file Cuvee doesn't know holds the switch as before: an install would
/// not make it known.
@Test(
    arguments: sections,
    [(unknownD3DMetal, tooOld), (noRoom, noD3DMetal), (tooOld, unknownFile)] as [(RayTracing.Cover, RayTracing.Cover)])
@MainActor func aFileOfAnUnknownBuildHoldsTheSwitchWhateverIsQueued(
    _ section: PatchSection, _ covers: (intel: RayTracing.Cover, arm: RayTracing.Cover)
) async throws {
    let found = found(section, .original, covers.intel, covers.arm)
    let (model, _) = await loaded(found, signedIn: true)
    model.setSelected(true, preview, in: .gptk)
    #expect(model.switchHint(section, for: try runner(model)) == found.unavailable)
    model.setSwitchShown(true, section, for: try runner(model))
    #expect(jobs(model).isEmpty)
}
