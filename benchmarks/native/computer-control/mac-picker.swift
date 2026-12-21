import AppKit

// Only the expected disposable Save URL can receive bytes. Never replace a file.
@MainActor
final class Picker: NSObject, NSApplicationDelegate, NSOpenSavePanelDelegate {
    let mode = CommandLine.arguments[2]
    var saving: Bool { mode.hasPrefix("save-") }
    lazy var panel: NSSavePanel = saving ? NSSavePanel() : NSOpenPanel()
    var customPanel: NSPanel?
    let expected = URL(fileURLWithPath: CommandLine.arguments[1]).standardizedFileURL
    let host = NSWindow(
        contentRect: NSRect(x: 160, y: 120, width: 850, height: 570),
        styleMask: [.titled, .closable], backing: .buffered, defer: false
    )

    func applicationDidFinishLaunching(_ notification: Notification) {
        host.title = "AmpleFile Picker Test"
        NSApp.activate(ignoringOtherApps: true)
        if mode == "custom" || mode == "canvas" {
            presentCustom()
            return
        }
        panel.title = host.title
        panel.directoryURL = expected.deletingLastPathComponent().deletingLastPathComponent()
        if let open = panel as? NSOpenPanel {
            open.allowsMultipleSelection = false
            open.canChooseDirectories = false
        } else {
            panel.nameFieldStringValue = "Untitled.txt"
            panel.isExtensionHidden = false
        }
        panel.canCreateDirectories = false
        panel.delegate = self
        if mode == "attached" || mode == "save-attached" {
            host.makeKeyAndOrderFront(nil)
            panel.beginSheetModal(for: host, completionHandler: finished)
        } else {
            panel.begin(completionHandler: finished)
            panel.makeKeyAndOrderFront(nil)
        }
        waitForPanel()
    }

    func waitForPanel() {
        if panel.isKeyWindow && NSApp.isActive {
            mark("ready")
        } else {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
                self?.waitForPanel()
            }
        }
    }

    func panelSelectionDidChange(_ sender: Any?) {
        if !saving && panel.url?.standardizedFileURL == expected { mark("match") }
    }

    func panel(_ sender: Any, validate url: URL) throws {
        guard url.standardizedFileURL == expected else {
            mark("mismatch")
            throw CocoaError(.userCancelled)
        }
    }

    func finished(_ response: NSApplication.ModalResponse) {
        let matched = response == .OK && panel.url?.standardizedFileURL == expected
        if matched && saving {
            do {
                try Data("AmpleFile save fixture\n".utf8).write(to: expected, options: .withoutOverwriting)
                mark("match")
            } catch {
                mark("writeFailed")
                return
            }
        }
        showResult(matched)
    }

    func showResult(_ matched: Bool) {
        let verb = saving ? "Saved" : "Accepted"
        let message = matched ? "\(verb) \(expected.lastPathComponent)" : "Cancelled"
        mark(matched ? "accepted" : "cancelled")
        host.title = message
        host.contentView = NSView()
        let label = NSTextField(labelWithString: message)
        label.frame = NSRect(x: 32, y: 260, width: 790, height: 44)
        label.font = .systemFont(ofSize: 22)
        host.contentView?.addSubview(label)
        host.makeKeyAndOrderFront(nil)
    }

    func mark(_ name: String) {
        FileHandle.standardOutput.write(Data("{\"event\":\"\(name)\"}\n".utf8))
    }
}

// A non-system picker. Both versions list the real test folder. The second
// draws its own controls so only a window image can locate its hit targets.
@MainActor
final class LibraryView: NSView {
    let urls: [URL]
    let confirm: (URL) -> Void
    let status = NSTextField(labelWithString: "No selection")
    let choose = NSButton(title: "Choose", target: nil, action: nil)
    var selected: Int?
    let drawn: Bool

    init(urls: [URL], drawn: Bool, confirm: @escaping (URL) -> Void) {
        self.urls = urls
        self.drawn = drawn
        self.confirm = confirm
        super.init(frame: NSRect(x: 0, y: 0, width: 660, height: 360))
        guard !drawn else { return }
        let header = NSTextField(labelWithString: "Choose a document from Library")
        header.font = .boldSystemFont(ofSize: 20)
        header.frame = NSRect(x: 30, y: 297, width: 600, height: 36)
        addSubview(header)
        for (index, url) in urls.enumerated() {
            let button = NSButton(title: url.lastPathComponent, target: self, action: #selector(pick))
            button.tag = index
            button.bezelStyle = .regularSquare
            button.frame = row(index)
            addSubview(button)
        }
        status.frame = NSRect(x: 30, y: 29, width: 410, height: 26)
        addSubview(status)
        choose.frame = confirmation
        choose.isEnabled = false
        choose.target = self
        choose.action = #selector(accept)
        addSubview(choose)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    var confirmation: NSRect { NSRect(x: 474, y: 20, width: 152, height: 48) }

    func row(_ index: Int) -> NSRect {
        NSRect(x: 32, y: 230 - 66 * index, width: 596, height: 52)
    }

    @objc func pick(_ button: NSButton) { select(button.tag) }

    func select(_ index: Int) {
        selected = index
        status.stringValue = "Selected " + urls[index].lastPathComponent
        choose.isEnabled = true
        needsDisplay = true
    }

    @objc func accept() {
        if let index = selected { confirm(urls[index]) }
    }

    override func mouseDown(with event: NSEvent) {
        guard drawn else { return }
        let point = convert(event.locationInWindow, from: nil)
        if let index = urls.indices.first(where: { row($0).contains(point) }) {
            select(index)
        } else if confirmation.contains(point) {
            accept()
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        guard drawn else { return }
        func label(_ text: String, _ x: CGFloat, _ y: CGFloat, _ size: CGFloat, _ color: NSColor) {
            (text as NSString).draw(at: NSPoint(x: x, y: y),
                withAttributes: [.font: NSFont.systemFont(ofSize: size, weight: .medium),
                                 .foregroundColor: color])
        }
        func fill(_ rect: NSRect, _ color: NSColor) {
            color.setFill()
            NSBezierPath(roundedRect: rect, xRadius: 9, yRadius: 9).fill()
        }
        NSColor.white.setFill()
        bounds.fill()
        label("Choose a document from Library", 32, 302, 22, .black)
        for (i, url) in urls.enumerated() {
            fill(row(i), selected == i ? .systemBlue : NSColor(white: 0.93, alpha: 1))
            label(url.lastPathComponent, 52, row(i).minY + 13, 20, selected == i ? .white : .black)
        }
        label(status.stringValue, 32, 33, 17, .black)
        fill(confirmation, selected == nil ? .gray : .systemBlue)
        label("Choose", 513, 32, 20, .white)
    }
}

extension Picker {
    func presentCustom() {
        let parent = expected.deletingLastPathComponent()
        guard let urls = try? FileManager.default.contentsOfDirectory(at: parent,
            includingPropertiesForKeys: nil, options: .skipsHiddenFiles), urls.count == 3 else {
            mark("wrongFolder")
            return
        }
        let view = LibraryView(urls: urls.sorted { $0.lastPathComponent < $1.lastPathComponent },
                               drawn: mode == "canvas") { [weak self] chosen in
            guard let self else { return }
            guard chosen.standardizedFileURL == expected else {
                mark("mismatch")
                return
            }
            mark("match")
            if let customPanel { host.endSheet(customPanel) }
            showResult(true)
        }
        if mode == "custom" {
            host.makeKeyAndOrderFront(nil)
            let sheet = NSPanel(contentRect: view.bounds, styleMask: [.titled],
                                backing: .buffered, defer: false)
            sheet.title = "Document Library"
            sheet.contentView = view
            customPanel = sheet
            host.beginSheet(sheet)
        } else {
            host.title = "Document Library"
            host.setContentSize(view.frame.size)
            host.contentView = view
            host.makeKeyAndOrderFront(nil)
        }
        mark("ready")
    }
}

MainActor.assumeIsolated {
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    let fixture = Picker()
    app.delegate = fixture
    withExtendedLifetime(fixture) { app.run() }
}
