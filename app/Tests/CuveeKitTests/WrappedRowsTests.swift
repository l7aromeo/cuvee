import Testing

@testable import CuveeKit

// The chips of "What games are told" wrap under the title rather than squeeze
// it: each case is one way the breaking could go wrong.

@Test func noItemsMakeNoRows() {
    #expect(WrappedRows.rows(widths: [], spacing: 6, within: 100).isEmpty)
}

@Test func itemsThatFitShareOneRow() {
    #expect(WrappedRows.rows(widths: [30, 30, 30], spacing: 5, within: 100) == [0..<3])
}

@Test func anItemThatWouldOverflowStartsTheNextRow() {
    #expect(WrappedRows.rows(widths: [40, 40, 40], spacing: 5, within: 100) == [0..<2, 2..<3])
}

@Test func anItemFillingTheRowExactlyStaysOnIt() {
    #expect(WrappedRows.rows(widths: [45, 50], spacing: 5, within: 100) == [0..<2])
}

@Test func theSpacingCountsTowardsTheWidth() {
    #expect(WrappedRows.rows(widths: [50, 50], spacing: 1, within: 100) == [0..<1, 1..<2])
}

@Test func aWiderItemHasARowOfItsOwnWithNoEmptyRowBefore() {
    #expect(WrappedRows.rows(widths: [150, 20, 150], spacing: 5, within: 100) == [0..<1, 1..<2, 2..<3])
}

@Test func anUnboundedWidthKeepsOneRow() {
    #expect(WrappedRows.rows(widths: [500, 500], spacing: 5, within: .infinity) == [0..<2])
}

@Test func everyRowAfterABreakFillsAgain() {
    #expect(
        WrappedRows.rows(widths: [60, 60, 20, 20, 60], spacing: 0, within: 100) == [0..<1, 1..<4, 4..<5])
}

@Test func aRowAfterABreakStartsWithoutSpacing() {
    #expect(WrappedRows.rows(widths: [60, 45, 50], spacing: 5, within: 100) == [0..<1, 1..<3])
}

@Test func everyGapOnARowCountsTowardsItsWidth() {
    // Three items fit in 95 only if the second gap is left out.
    #expect(WrappedRows.rows(widths: [30, 30, 30], spacing: 5, within: 95) == [0..<2, 2..<3])
}
