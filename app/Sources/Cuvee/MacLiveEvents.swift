import AppKit
import CoreServices
import CuveeKit
import Network

/// macOS's own events for ``LiveState``: apps opening and quitting, files
/// changing, waking from sleep, the network, coming to the front and the
/// window's visibility. Each only turns into a ``LiveEvent``; what to read
/// again is LiveState's decision.
@MainActor
final class MacLiveEvents: LiveEventSource {
    let events: AsyncStream<LiveEvent>
    private let continuation: AsyncStream<LiveEvent>.Continuation
    private var observers: [NSObjectProtocol] = []
    private let network = NWPathMonitor()
    private var files: FileWatch?
    private var folders: [URL: DispatchSourceFileSystemObject] = [:]
    /// False on sample data, whose runners and bottles are not on disk.
    private let watchesFiles: Bool

    /// How long FSEvents gathers changes before it reports them.
    private static let fileLatency: CFTimeInterval = 0.3

    init(watchesFiles: Bool) {
        self.watchesFiles = watchesFiles
        (events, continuation) = AsyncStream.makeStream(bufferingPolicy: .unbounded)
        let workspace = NSWorkspace.shared.notificationCenter
        let send = continuation
        observers = [
            workspace.addObserver(forName: NSWorkspace.didLaunchApplicationNotification, object: nil, queue: .main) {
                if let url = Self.bundle(of: $0) { send.yield(.launched(url)) }
            },
            workspace.addObserver(forName: NSWorkspace.didTerminateApplicationNotification, object: nil, queue: .main) {
                if let url = Self.bundle(of: $0) { send.yield(.quit(url)) }
            },
            workspace.addObserver(forName: NSWorkspace.didWakeNotification, object: nil, queue: .main) { _ in
                send.yield(.woke)
            },
            NotificationCenter.default.addObserver(
                forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main
            ) { _ in send.yield(.becameActive) },
            NotificationCenter.default.addObserver(
                forName: NSApplication.didChangeOcclusionStateNotification, object: nil, queue: .main
            ) { _ in
                send.yield(.visible(MainActor.assumeIsolated { NSApp.occlusionState.contains(.visible) }))
            },
        ]
        // The first answer says how the network is now.
        network.pathUpdateHandler = { path in send.yield(.network(online: path.status == .satisfied)) }
        network.start(queue: DispatchQueue(label: "Cuvee network"))
    }

    isolated deinit {
        for observer in observers {
            NSWorkspace.shared.notificationCenter.removeObserver(observer)
            NotificationCenter.default.removeObserver(observer)
        }
        network.cancel()
        for folder in folders.values { folder.cancel() }
        continuation.finish()
    }

    /// The bundle of the app a workspace notification is about.
    private nonisolated static func bundle(of note: Notification) -> URL? {
        (note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication)?.bundleURL
    }

    func watch(deep: Set<URL>, shallow: Set<URL>) {
        guard watchesFiles else { return }
        let existing = deep.filter { FileManager.default.fileExists(atPath: $0.path(percentEncoded: false)) }
        if files?.roots != existing {
            files = existing.isEmpty ? nil : FileWatch(roots: existing, latency: Self.fileLatency, send: continuation)
        }
        for (folder, source) in folders where !shallow.contains(folder) {
            source.cancel()
            folders[folder] = nil
        }
        for folder in shallow where folders[folder] == nil {
            folders[folder] = Self.watchEntries(of: folder, send: continuation)
        }
    }

    /// Reports `folder` itself whenever something in it is added, removed or
    /// renamed; nothing below it.
    private static func watchEntries(
        of folder: URL, send: AsyncStream<LiveEvent>.Continuation
    ) -> DispatchSourceFileSystemObject? {
        let descriptor = open(folder.path(percentEncoded: false), O_EVTONLY)
        guard descriptor >= 0 else { return nil }
        let source = DispatchSource.makeFileSystemObjectSource(
            fileDescriptor: descriptor, eventMask: [.write, .rename, .delete], queue: .main)
        source.setEventHandler { send.yield(.filesChanged([folder])) }
        source.setCancelHandler { close(descriptor) }
        source.resume()
        return source
    }
}

/// One FSEvents stream over `roots`, reporting each file that changed.
private final class FileWatch {
    let roots: Set<URL>
    private let stream: FSEventStreamRef
    private let sink: Sink

    /// What the C callback reaches through its context pointer.
    private final class Sink: Sendable {
        let send: AsyncStream<LiveEvent>.Continuation
        init(_ send: AsyncStream<LiveEvent>.Continuation) { self.send = send }
    }

    init?(roots: Set<URL>, latency: CFTimeInterval, send: AsyncStream<LiveEvent>.Continuation) {
        self.roots = roots
        sink = Sink(send)
        var context = FSEventStreamContext(
            version: 0, info: Unmanaged.passUnretained(sink).toOpaque(), retain: nil, release: nil,
            copyDescription: nil)
        let callback: FSEventStreamCallback = { _, info, count, paths, _, _ in
            guard let info else { return }
            let sink = Unmanaged<Sink>.fromOpaque(info).takeUnretainedValue()
            let names = unsafeBitCast(paths, to: NSArray.self) as? [String] ?? []
            let changed = names.prefix(count).map { URL(filePath: $0) }
            if !changed.isEmpty { sink.send.yield(.filesChanged(changed)) }
        }
        let flags = FSEventStreamCreateFlags(
            kFSEventStreamCreateFlagFileEvents | kFSEventStreamCreateFlagUseCFTypes
                | kFSEventStreamCreateFlagWatchRoot)
        guard
            let stream = FSEventStreamCreate(
                nil, callback, &context, roots.map { $0.path(percentEncoded: false) } as CFArray,
                FSEventStreamEventId(kFSEventStreamEventIdSinceNow), latency, flags)
        else { return nil }
        self.stream = stream
        FSEventStreamSetDispatchQueue(stream, .main)
        FSEventStreamStart(stream)
    }

    deinit {
        FSEventStreamStop(stream)
        FSEventStreamInvalidate(stream)
        FSEventStreamRelease(stream)
    }
}
