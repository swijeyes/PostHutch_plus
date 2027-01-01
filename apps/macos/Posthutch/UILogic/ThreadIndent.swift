// Indentation of threaded rows: one step per reply level, capped so a deep
// thread (the core allows depth 32) cannot push the subject out of the column.
import Foundation

enum ThreadIndent {
    static let step: CGFloat = 12
    static let maxLevels: UInt32 = 6

    static func points(depth: UInt32) -> CGFloat { CGFloat(min(depth, maxLevels)) * step }
}
