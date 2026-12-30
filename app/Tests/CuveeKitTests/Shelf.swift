import Foundation

@testable import CuveeKit

/// An engine over values the test sets: runners, bottles, and what Apple and
/// DXMT list. It keeps every job and ends it as the engine would: a GPU
/// identity job leaves a bottle whose backend takes no identity alone with
/// its reason, and any other row is changed, unless `refusal` or `outcomes`
/// says otherwise. The values stay as they are until the test sets others.
final class Shelf: PatchEngine, @unchecked Sendable {
    private struct State {
        var runners: [Runner]
        var bottles: [Bottle]
        var refusal: String?
        var outcomes: [URL: Outcome] = [:]
        var leftToDo: [URL: [Remedy]] = [:]
        var jobs: [Job] = []
    }

    /// Bottles outside CrossOver's folder, there to be picked by hand.
    let elsewhere: [Bottle]
    /// Apple's GPTK versions and DXMT's builds, newest first.
    let versions: [GPTKVersion]
    let builds: [DXMTBuild]
    private let lock = NSLock()
    private var state: State

    init(
        runners: [Runner], bottles: [Bottle], elsewhere: [Bottle] = [], versions: [GPTKVersion] = [],
        builds: [DXMTBuild] = []
    ) {
        self.elsewhere = elsewhere
        self.versions = versions
        self.builds = builds
        state = State(runners: runners, bottles: bottles)
    }

    /// The runners and what CrossOver's folder holds, as the next check
    /// reads them.
    var runners: [Runner] {
        get { lock.withLock { state.runners } }
        set { lock.withLock { state.runners = newValue } }
    }
    var bottles: [Bottle] {
        get { lock.withLock { state.bottles } }
        set { lock.withLock { state.bottles = newValue } }
    }
    /// Why the next jobs leave every bottle alone, when set.
    var refusal: String? {
        get { lock.withLock { state.refusal } }
        set { lock.withLock { state.refusal = newValue } }
    }
    /// How the next jobs end in the rows named, instead of changing them.
    var outcomes: [URL: Outcome] {
        get { lock.withLock { state.outcomes } }
        set { lock.withLock { state.outcomes = newValue } }
    }
    /// What games are told by each runner or bottle named leaves to do, with
    /// what fixes it; the others tell the picked card.
    var leftToDo: [URL: [Remedy]] {
        get { lock.withLock { state.leftToDo } }
        set { lock.withLock { state.leftToDo = newValue } }
    }
    /// Every job the model ran, in order.
    var jobs: [Job] { lock.withLock { state.jobs } }

    func listRunners() async throws -> [Runner] { runners }
    func inspectRunner(at url: URL) async throws -> Runner {
        guard let runner = runners.first(where: { $0.path == url }) else { throw EngineError.notImplemented("") }
        return runner
    }
    func listBottles() async throws -> [Bottle] { bottles }
    func inspectBottle(at url: URL) async throws -> Bottle {
        guard let bottle = (bottles + elsewhere).first(where: { $0.path == url }) else {
            throw EngineError.notImplemented("")
        }
        return bottle
    }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success(versions), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: builds) }
    func gamesSee(runner: URL, card: Card) async throws -> GamesSee { read(runner) }
    func gamesSee(bottle: URL, runner: URL, card: Card) async throws -> GamesSee { read(bottle) }

    private func read(_ target: URL) -> GamesSee {
        guard let remedies = leftToDo[target] else { return GamesSee(readings: []) }
        return GamesSee(readings: [
            LayerReading(layer: .dxgi, verdict: .other, shortOfCard: "It reports another card.", remedies: remedies)
        ])
    }

    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        lock.withLock { state.jobs.append(job) }
        let outcomes = job.targets.map { ($0, outcome(of: $0, in: job)) }
        return AsyncThrowingStream { continuation in
            for (target, outcome) in outcomes { continuation.yield(.finished(target: target, outcome)) }
            continuation.finish()
        }
    }

    private func outcome(of target: URL, in job: Job) -> Outcome {
        if let outcome = outcomes[target] { return outcome }
        guard let bottle = (bottles + elsewhere).first(where: { $0.path == target }) else { return .done }
        if let refusal { return .refused(refusal) }
        if case .applyWineIdentity = job, case .notApplicable(let reason) = bottle.identity { return .refused(reason) }
        return .done
    }
}
