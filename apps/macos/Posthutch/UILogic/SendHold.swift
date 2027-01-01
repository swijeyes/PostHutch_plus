// The send-undo hold: how long is left and what the banner says.
import Foundation

enum SendHold {
    /// Whole seconds left (rounded up) until `sendAt`; 0 once it has passed.
    static func secondsRemaining(sendAt: Int64, now: Date) -> Int {
        let left = Double(sendAt) - now.timeIntervalSince1970
        return left <= 0 ? 0 : Int(left.rounded(.up))
    }

    /// A message with a hold is withdrawable until its first attempt.
    static func isHeld(sendAt: Int64, now: Date) -> Bool { secondsRemaining(sendAt: sendAt, now: now) > 0 }

    static func banner(secondsRemaining n: Int) -> String {
        "Sending in \(n) second\(n == 1 ? "" : "s"). Press Cmd-Z or Cancel to stop it."
    }
}
