// Table pieces for Modern flat: row view (white / faint alternate rows, solid
// accent selection with white text), column header cell (flat, sorted column
// lightly tinted). In Ultra Modern the header cell falls back to the system
// drawing and the delegate returns the system row view.
import AppKit

final class FlatRowView: NSTableRowView {
    /// Odd rows get the alternate tint (list only).
    var alternate = false
    /// Sidebar rows have no background of their own.
    var isSidebar = false

    override var interiorBackgroundStyle: NSView.BackgroundStyle {
        isSelected && isEmphasized ? .emphasized : .normal
    }

    override func drawBackground(in dirtyRect: NSRect) {
        guard !isSidebar else { return }
        Theme.shared.color(alternate ? .listAlt : .listBg).setFill()
        bounds.fill()
    }

    override func drawSelection(in dirtyRect: NSRect) {
        let token: Token = isSidebar ? (isEmphasized ? .sourceSel : .sourceSelBlur) : (isEmphasized ? .listSel : .listSelBlur)
        let colour = Theme.shared.color(token)
        if isSidebar && isEmphasized {
            // Source-list selection: a soft top-to-bottom gradient.
            let top = colour.blended(withFraction: 0.22, of: .white) ?? colour
            NSGradient(starting: top, ending: colour)?.draw(in: bounds, angle: isFlipped ? 90 : 270)
            return
        }
        if !isSidebar && isEmphasized {
            // The mockup's Aqua selection: lighter at the top.
            NSGradient(starting: Theme.shared.color(.listSelTop), ending: colour)?.draw(in: bounds, angle: isFlipped ? 90 : 270)
            return
        }
        colour.setFill()
        bounds.fill()
    }

    override var isEmphasized: Bool { didSet { needsDisplay = true } }
}

final class FlatHeaderCell: NSTableHeaderCell {
    override func draw(withFrame cellFrame: NSRect, in controlView: NSView) {
        guard Theme.shared.isModern else {
            super.draw(withFrame: cellFrame, in: controlView)
            return
        }
        let header = controlView as? NSTableHeaderView
        let key = header?.tableView?.sortDescriptors.first?.key
        let sorted = key != nil && key == header?.tableView?.tableColumns.first(where: { $0.headerCell === self })?.sortDescriptorPrototype?.key
        let theme = Theme.shared
        // Mockup: a light grey gradient header, the sorted column in Aqua blue.
        let top = theme.color(sorted ? .headerSortTop : .chromeTop), bottom = theme.color(sorted ? .headerSortBg : .chromeBottom)
        NSGradient(starting: top, ending: bottom)?.draw(in: cellFrame, angle: controlView.isFlipped ? 90 : 270)
        theme.color(.headerBorder).setFill()
        NSRect(x: cellFrame.maxX - 1, y: cellFrame.minY + 3, width: 1, height: max(0, cellFrame.height - 6)).fill()
        theme.color(.edge).setFill()
        NSRect(x: cellFrame.minX, y: cellFrame.maxY - 1, width: cellFrame.width, height: 1).fill()
        textColor = theme.color(.listText)
        drawInterior(withFrame: cellFrame.insetBy(dx: 2, dy: 0), in: controlView)
    }
}

/// Header strip behind and after the columns.
final class FlatHeaderView: NSTableHeaderView {
    override func draw(_ dirtyRect: NSRect) {
        if Theme.shared.isModern {
            NSGradient(starting: Theme.shared.color(.chromeTop), ending: Theme.shared.color(.chromeBottom))?.draw(in: bounds, angle: isFlipped ? 90 : 270)
        }
        super.draw(dirtyRect)
    }
}
