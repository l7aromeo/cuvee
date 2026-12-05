/// How a run of side-by-side items breaks into rows within a width, as text
/// wraps: each row takes items in order while they fit, and an item wider
/// than the width has a row of its own rather than being cut.
public enum WrappedRows {
    /// The ranges of `widths`' indices that share a row, in order; none for
    /// no items. `spacing` sits between neighbours on a row; an unbounded
    /// `width` keeps every item on one row.
    public static func rows(widths: [Double], spacing: Double, within width: Double) -> [Range<Int>] {
        var rows: [Range<Int>] = []
        var start = 0
        var used = 0.0
        for (index, itemWidth) in widths.enumerated() {
            if index > start, used + spacing + itemWidth > width {
                rows.append(start..<index)
                start = index
                used = 0
            }
            used += (index > start ? spacing : 0) + itemWidth
        }
        if start < widths.count { rows.append(start..<widths.count) }
        return rows
    }
}
