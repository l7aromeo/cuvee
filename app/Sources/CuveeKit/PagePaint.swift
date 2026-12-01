import CoreGraphics

/// Tells a web page that has drawn its content from one that is still blank,
/// by looking at a snapshot of it: no script runs in the page.
///
/// Apple's sign-in page finishes loading, as WebKit counts it, seconds before
/// its sign-in form appears, so navigation events cannot say when the user
/// can start. The snapshot can: a blank page is one colour, a drawn form is
/// not.
public enum PagePaint {
    /// Side of the square grid the snapshot is reduced to before counting.
    /// Small enough to be cheap every few hundred milliseconds, large enough
    /// that a line of text still shows up in it.
    static let sampleSide = 48

    /// Largest difference, on any 0–255 channel, between two points still
    /// counted as the same colour: absorbs gradients and antialiasing.
    static let channelTolerance = 24

    /// Share of sampled points that must differ from the most common colour
    /// for the page to count as drawn. A logo alone stays below it; a heading,
    /// a field and a line of text exceed it.
    static let drawnShare = 0.01

    /// True when the image holds more than its background colour.
    public static func hasContent(_ image: CGImage) -> Bool {
        guard let points = samples(of: image), !points.isEmpty else { return false }
        let background = mostCommon(points)
        let differing = points.filter { !$0.isClose(to: background) }.count
        return Double(differing) / Double(points.count) >= drawnShare
    }

    private struct Point: Hashable {
        var red: UInt8
        var green: UInt8
        var blue: UInt8

        func isClose(to other: Point) -> Bool {
            abs(Int(red) - Int(other.red)) <= channelTolerance
                && abs(Int(green) - Int(other.green)) <= channelTolerance
                && abs(Int(blue) - Int(other.blue)) <= channelTolerance
        }
    }

    /// The image drawn into a small RGBA grid, one point per cell.
    private static func samples(of image: CGImage) -> [Point]? {
        let side = sampleSide
        let bytesPerPixel = 4
        var bytes = [UInt8](repeating: 0, count: side * side * bytesPerPixel)
        let drawn: Bool = bytes.withUnsafeMutableBytes { buffer in
            guard
                let context = CGContext(
                    data: buffer.baseAddress, width: side, height: side, bitsPerComponent: 8,
                    bytesPerRow: side * bytesPerPixel, space: CGColorSpaceCreateDeviceRGB(),
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
            else { return false }
            context.interpolationQuality = .medium
            context.draw(image, in: CGRect(x: 0, y: 0, width: side, height: side))
            return true
        }
        guard drawn else { return nil }
        return stride(from: 0, to: bytes.count, by: bytesPerPixel).map { index in
            Point(red: bytes[index], green: bytes[index + 1], blue: bytes[index + 2])
        }
    }

    /// The most frequent colour, after rounding away the small differences
    /// the tolerance would ignore anyway.
    private static func mostCommon(_ points: [Point]) -> Point {
        let step = UInt8(channelTolerance)
        func round(_ value: UInt8) -> UInt8 { value / step * step }
        var counts: [Point: (count: Int, example: Point)] = [:]
        for point in points {
            let key = Point(red: round(point.red), green: round(point.green), blue: round(point.blue))
            counts[key, default: (0, point)].count += 1
        }
        return counts.values.max { $0.count < $1.count }?.example ?? points[0]
    }
}
