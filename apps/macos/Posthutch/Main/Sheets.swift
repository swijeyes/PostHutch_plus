// Small SwiftUI sheets presented from AppKit: the key cheat-sheet, the folder
// chooser (`g` go to folder, `s` save to folder), and the `;` select-by-
// criteria prompt. `presentSheet` turns "show a sheet, wait for its answer"
// into one awaited call.
import AppKit
import SwiftUI

/// Presents `build(finish)` as a sheet over `parent` and returns what `finish`
/// was called with (nil when cancelled). `finish` is safe to call twice.
@MainActor
func presentSheet<T>(over parent: NSViewController, _ build: @escaping (@escaping (T?) -> Void) -> AnyView) async -> T? {
    await withCheckedContinuation { (continuation: CheckedContinuation<T?, Never>) in
        var host: NSViewController?
        var done = false
        let finish: (T?) -> Void = { value in
            guard !done else { return }
            done = true
            if let host { parent.dismiss(host) }
            continuation.resume(returning: value)
        }
        host = NSHostingController(rootView: build(finish))
        if let host { parent.presentAsSheet(host) }
    }
}

// MARK: - Cheat-sheet

struct CheatSheetView: View {
    let entries: [KeymapEntry]
    let purist: Bool
    let onDone: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Keyboard shortcuts").font(.title2.bold())
                Spacer()
                Text(purist ? "Pine-purist mode: on" : "Pine-purist mode: off").font(.caption).foregroundStyle(.secondary)
            }
            Text("These keys work while the message list has focus. Change them in keymap.toml.")
                .font(.caption).foregroundStyle(.secondary)
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    ForEach(CheatSheet.sections(entries, purist: purist), id: \.title) { section in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(section.title).font(.headline)
                            ForEach(section.rows, id: \.title) { row in
                                HStack(alignment: .firstTextBaseline) {
                                    Text(row.keys).font(.system(.body, design: .monospaced)).frame(width: 110, alignment: .leading)
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(row.title).bold()
                                        Text(row.detail).font(.caption).foregroundStyle(.secondary)
                                        if let note = row.note { Text(note).font(.caption2).foregroundStyle(.tertiary) }
                                    }
                                }
                            }
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .themedScrollers()
            HStack { Spacer(); Button("Done", action: onDone).keyboardShortcut(.cancelAction) }
        }
        .padding(16)
        .frame(width: 560, height: 520)
    }
}

// MARK: - Folder chooser

struct FolderOption: Identifiable, Equatable {
    var id: Int64
    var title: String
}

struct FolderChooserView: View {
    let title: String
    let options: [FolderOption]
    let onPick: (Int64?) -> Void
    @State private var filter = ""

    private var shown: [FolderOption] {
        let f = filter.trimmingCharacters(in: .whitespaces).lowercased()
        return f.isEmpty ? options : options.filter { $0.title.lowercased().contains(f) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title).font(.headline)
            TextField("Type to filter", text: $filter)
                .onSubmit { if let first = shown.first { onPick(first.id) } }
            List(shown) { option in
                Button(option.title) { onPick(option.id) }.buttonStyle(.plain)
            }
            .frame(minHeight: 200)
            .themedScrollers()
            HStack { Spacer(); Button("Cancel") { onPick(nil) }.keyboardShortcut(.cancelAction) }
        }
        .padding(16)
        .frame(width: 380, height: 360)
    }
}

// MARK: - Select by criteria

struct CriteriaSheetView: View {
    let onPick: (SelectionCriteria?) -> Void
    @State private var form = CriteriaForm()

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Select messages matching").font(.headline)
            Form {
                TextField("From contains", text: $form.from)
                TextField("Subject contains", text: $form.subject)
                Picker("State", selection: $form.flag) {
                    Text("Any").tag(FlagCriterion?.none)
                    Text("Unread").tag(FlagCriterion?.some(.unread))
                    Text("Read").tag(FlagCriterion?.some(.read))
                    Text("Flagged").tag(FlagCriterion?.some(.flagged))
                    Text("Not flagged").tag(FlagCriterion?.some(.unflagged))
                    Text("Answered").tag(FlagCriterion?.some(.answered))
                    Text("Marked deleted").tag(FlagCriterion?.some(.deleted))
                }
            }
            HStack {
                Spacer()
                Button("Cancel") { onPick(nil) }.keyboardShortcut(.cancelAction)
                Button("Select") { onPick(form.criteria()) }.keyboardShortcut(.defaultAction).disabled(form.criteria() == nil)
            }
        }
        .padding(16)
        .frame(width: 380)
    }
}
