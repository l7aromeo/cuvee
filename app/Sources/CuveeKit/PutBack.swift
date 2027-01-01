import Foundation

/// Putting everything back: the one change the switch at the top of a page
/// (EverythingSwitch.swift) queues when it is turned off with everything
/// applied. Apply then puts back what Restore Originals does at once
/// (RestoreOriginals.swift): the runner, and Cuvee's files in its bottles,
/// but for those another CrossOver still has Cuvee's GPTK or DXMT for.
///
/// It is one change for the whole page, never one per row: while it is
/// queued, the page's rows wait on it, so none can be queued against it.
/// What it does is read from disk each time, so a run that was stopped goes
/// on with what is left.
extension AppModel {
    /// What putting a page back does in one section: whether the runner's own
    /// row goes back, and which bottles do.
    struct PutBackStep {
        let section: PatchSection
        let ofRunner: Bool
        let bottles: [URL]
    }

    /// Whether everything on `runner`'s page is queued to be put back.
    public func isPutBackQueued(on runner: Runner) -> Bool {
        pagesPutBack.contains(runner.path)
    }

    /// Whether the page itself says why none of `runner`'s rows can change:
    /// what holds the runner, or that all of them are queued to be put back.
    /// The rows then need not repeat it.
    public func pageSaysWhy(of runner: Runner) -> Bool {
        !runner.blockers.isEmpty || isPutBackQueued(on: runner)
    }

    /// Why no part of `runner`'s page can be changed on its own while all of
    /// it is queued to be put back; nil while it is not.
    public func waitsForPutBack(on runner: Runner) -> String? {
        isPutBackQueued(on: runner) ? Self.waitsForPutBack : nil
    }

    /// Why nothing on `runner`'s page but the switch at its top can be used
    /// now, as the help of each control: jobs run, or the page is queued to
    /// be put back. Nil while it can.
    public func pageWaits(of runner: Runner) -> String? {
        run.isRunning ? busyNote ?? Self.remedyWaitsForRun : waitsForPutBack(on: runner)
    }

    func queuePutBack(on runner: Runner) {
        pagesPutBack.insert(runner.path)
        ticksChangedSinceRun = true
    }

    /// Drops each queued put-back that has nothing left to put back, or whose
    /// runner went or can no longer be changed at all.
    func settlePutBacks() {
        pagesPutBack = pagesPutBack.filter { page in
            runners.contains {
                $0.path == page && $0.blockers.allSatisfy(\.kind.holdsTick) && !putBackSteps(on: $0).isEmpty
            }
        }
    }

    // MARK: - What goes back

    /// What there is to put back on `runner`'s page, whether or not
    /// something holds the runner. GPTK and DXMT whose original was never
    /// kept stay, since nothing can take their place.
    func putBackSteps(on runner: Runner) -> [PutBackStep] {
        let own = restorableSections(of: runner).filter { $0 != .dxmt || runner.dxmtRestorable }
        return sections(of: runner).compactMap { section in
            let step = PutBackStep(
                section: section, ofRunner: own.contains(section), bottles: putBackBottles(in: section, on: runner))
            return step.ofRunner || !step.bottles.isEmpty ? step : nil
        }
    }

    /// The bottles on `runner`'s page whose files in `section` go back with
    /// it. A page put back later in the same Apply that shows one takes it
    /// instead, so each goes back once.
    private func putBackBottles(in section: PatchSection, on runner: Runner) -> [URL] {
        let later = runners.drop { $0.path != runner.path }.dropFirst().filter(isPutBackQueued(on:))
        return bottlesHoldingFiles(of: section, on: runner).filter { bottle in
            crossOvers(needing: section, in: bottle, besides: runner).allSatisfy(isPutBackQueued(on:))
                && !later.contains { $0.runs(bottle) }
        }.map(\.path)
    }

    /// The bottles `runner` runs that hold Cuvee's files of `section`. One
    /// that runs games with something else by now is among them: it has no
    /// row any more, so nothing else takes them out.
    func bottlesHoldingFiles(of section: PatchSection, on runner: Runner) -> [Bottle] {
        guard Self.pagedSections.contains(section) else { return [] }
        return runnableBottles(on: runner).filter { canRestore(bottle: $0, in: section) }
    }

    /// The CrossOvers besides `runner` that run `bottle` and need Cuvee's
    /// files of `section` in it: they have the build those are copies of, and
    /// keep it.
    func crossOvers(needing section: PatchSection, in bottle: Bottle, besides runner: Runner) -> [Runner] {
        runners.filter { other in
            other.path != runner.path && other.runs(bottle)
                && Self.isCuveeInstall(section == .gptk ? other.gptk : other.dxmt) && !goesBack(section, other.path)
        }
    }

    /// What goes back, as the page's line and Review name it. The bottles
    /// themselves stay.
    func putBackNames(on runner: Runner) -> String {
        let steps = putBackSteps(on: runner)
        let parts: [PagePart] =
            steps.filter(\.ofRunner).map { .section($0.section) }
            + Set(steps.flatMap(\.bottles)).map { .bottle($0) }
        return Self.names(of: parts, inBottles: "Cuvee's files in ")
    }

    // MARK: - In Apply

    /// The jobs of every queued put-back, each with the page it is for.
    var plannedPutBacks: [(page: URL, job: Job)] {
        runners.filter(isPutBackQueued(on:)).flatMap { runner in
            putBackSteps(on: runner).compactMap { step in
                putBackJob(step, on: runner).map { (runner.path, $0) }
            }
        }
    }

    private func putBackJob(_ step: PutBackStep, on runner: Runner) -> Job? {
        let own = step.ofRunner ? [runner.path] : []
        return switch step.section {
        case .gptk: .restoreGPTK(runners: own, bottles: step.bottles)
        case .dxmt: .restoreDXMT(runners: own, bottles: step.bottles)
        case .wine:
            // Those put back before it no longer report the identity then.
            .restoreWineIdentity(
                runner: runner.path,
                bottles: identityRestoreBottles(
                    of: runner,
                    after: Set(runners.prefix { $0.path != runner.path }.filter(isPutBackQueued(on:)).map(\.path))))
        case .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            Self.switchOff(step.section, of: runner.path)
        }
    }

    // MARK: - In Review

    /// One item per page put back, naming what goes, so nothing is taken out
    /// unseen.
    var putBackItems: [ReviewItem] {
        runners.filter(isPutBackQueued(on:)).map { runner in
            let stay = Self.pagedSections.contains { section in
                bottlesHoldingFiles(of: section, on: runner).contains { bottle in
                    !crossOvers(needing: section, in: bottle, besides: runner).allSatisfy(isPutBackQueued(on:))
                }
            }
            return ReviewItem(
                // The page's rows wait, so no other item has this key.
                key: ResultKey(.wine, runner.path), title: Self.putEverythingBack, target: runner.name,
                does: "Takes out \(putBackNames(on: runner)).", downloads: nil,
                replaces: "Puts back what \(runner.kind.title) ships, kept before Cuvee's first change.",
                keeps: stay ? Self.bottlesStay : nil, cannotKeep: Self.staysForGood(on: runner))
        }
    }

    static let putEverythingBack = "Put everything back"
    /// The way out, in the line of the switch.
    static let keepsEverything = "Turn this on to keep everything as it is."
    /// Why no row of a page can change while it is queued to be put back.
    private static let waitsForPutBack =
        "Everything on this page is queued to be put back. Turn on the switch at the top to keep it."
    static let nothingToPutBack = "Nothing of Cuvee's here can be put back."
    static let bottlesStay = "Bottles keep Cuvee's files while another CrossOver has Cuvee's GPTK or DXMT."
}
