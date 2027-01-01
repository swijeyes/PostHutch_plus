// Decides whether a sync status is the outcome of the sync the UI asked for.
// The core's `SyncStatus.attempt` counts sync starts per account (ADR-0049):
// read it before `syncNow` and accept only a Failed/Idle status with a higher
// attempt, so a stale status from an earlier attempt is never mistaken for the
// result of this request.
import Foundation

enum SyncOutcome: Equatable {
    case pending
    case succeeded
    case failed

    /// `baseline` is the attempt number read before the request (0 = none yet).
    static func decide(baseline: UInt64, status: SyncStatus) -> SyncOutcome {
        guard status.attempt > baseline else { return .pending }
        switch status.phase {
        case .failed: return .failed
        case .idle: return status.lastSuccess != nil ? .succeeded : .pending
        case .syncing, .stopped: return .pending
        }
    }
}
