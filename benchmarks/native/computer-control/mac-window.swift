// swiftc mac-window.swift -o /tmp/AmpleFileFixture && /tmp/AmpleFileFixture
// Local AppKit events only. Use disposable text. Save prints the field to stdout.
// The ready and geometry records give window-relative points, including the title
// bar. For image coordinates, scale each axis by image size / frame size.
import AppKit

// The text field's tracking loop dequeues mouse-up directly, bypassing
// local event monitors. Count each release once, at the queue boundary.
private final class FixtureApplication: NSApplication {
    var released: ((NSEvent) -> Void)?

    override func nextEvent(matching mask: NSEvent.EventTypeMask, until expiration: Date?,
                            inMode mode: RunLoop.Mode, dequeue deq: Bool) -> NSEvent? {
        let event = super.nextEvent(matching: mask, until: expiration, inMode: mode, dequeue: deq)
        if deq, let event, [.leftMouseUp, .rightMouseUp, .otherMouseUp].contains(event.type) {
            released?(event)
        }
        return event
    }
}

private extension NSRect {
    var center: NSPoint { NSPoint(x: midX, y: midY) }
}

// Draw these targets directly so a visual test must locate them in the image.
private final class Pad: NSView {
    let start = NSRect(x: 0, y: 0, width: 160, height: 100)
    let end = NSRect(x: 196, y: 0, width: 160, height: 100)
    let wheel = NSRect(x: 392, y: 0, width: 160, height: 100)
    var report: ((String) -> Void)?
    private var cursor: NSPoint?
    private var dropped = false
    private var scrolls = 0

    override func draw(_ dirtyRect: NSRect) {
        func tile(_ rect: NSRect, _ label: String, _ color: NSColor) {
            color.setFill()
            NSBezierPath(roundedRect: rect, xRadius: 12, yRadius: 12).fill()
            let title = NSAttributedString(string: label, attributes: [
                .font: NSFont.boldSystemFont(ofSize: 18), .foregroundColor: NSColor.white,
            ])
            let size = title.size()
            title.draw(at: NSPoint(x: rect.midX - size.width / 2, y: rect.midY - size.height / 2))
        }
        tile(start, "Drag", .systemIndigo)
        tile(end, dropped ? "Dropped" : "Drop", dropped ? .systemGreen : .systemPurple)
        tile(wheel, scrolls == 0 ? "Scroll" : "Scroll \(scrolls)", .systemBrown)
        if let cursor {
            NSColor.white.setFill()
            NSBezierPath(ovalIn: NSRect(x: cursor.x - 6, y: cursor.y - 6, width: 12, height: 12)).fill()
        }
    }

    override func mouseDown(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        cursor = start.contains(point) ? point : nil
        dropped = false
        needsDisplay = true
    }

    override func mouseDragged(with event: NSEvent) {
        guard cursor != nil else { return }
        cursor = convert(event.locationInWindow, from: nil)
        needsDisplay = true
    }

    override func mouseUp(with event: NSEvent) {
        guard let cursor else { return }
        dropped = end.contains(cursor) && end.contains(convert(event.locationInWindow, from: nil))
        self.cursor = nil
        needsDisplay = true
        report?(dropped ? "drop" : "miss")
    }

    override func scrollWheel(with event: NSEvent) {
        guard wheel.contains(convert(event.locationInWindow, from: nil)) else { return }
        scrolls += 1
        needsDisplay = true
        report?("scroll")
    }
}

@MainActor
private final class Fixture: NSObject, NSApplicationDelegate, NSWindowDelegate, NSTextFieldDelegate {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 600, height: 300),
                          styleMask: [.titled, .closable], backing: .buffered, defer: false)
    let field = NSTextField(frame: NSRect(x: 24, y: 190, width: 412, height: 28))
    let button = NSButton(title: "Save", target: nil, action: nil)
    let pad = Pad(frame: NSRect(x: 24, y: 66, width: 552, height: 100))
    let status = NSTextField(labelWithString: "")
    var counts: [String: Int] = [:]
    var monitor: Any?

    func applicationDidFinishLaunching(_ notification: Notification) {
        window.title = "AmpleFile Computer Control Fixture"
        window.isReleasedWhenClosed = false
        window.acceptsMouseMovedEvents = true
        let heading = NSTextField(labelWithString: "Test Text     •     Save logs test data     •     ⌘K Shortcut")
        heading.frame = NSRect(x: 24, y: 244, width: 552, height: 26)
        heading.font = .systemFont(ofSize: 17, weight: .semibold)
        field.placeholderString = "Test Text"
        field.setAccessibilityLabel("Test Text")
        field.delegate = self
        button.frame = NSRect(x: 450, y: 188, width: 126, height: 32)
        button.target = self
        button.action = #selector(save)
        pad.report = { [weak self] name in self?.emit(name) }
        status.frame = NSRect(x: 24, y: 19, width: 552, height: 20)
        status.font = .monospacedDigitSystemFont(ofSize: 14, weight: .medium)
        for view in [heading, field, button, pad, status] {
            window.contentView?.addSubview(view)
        }
        window.initialFirstResponder = field
        window.center()
        // Show the fixture without activating it. The test explicitly asks for focus.
        window.orderFront(nil)
        window.delegate = self
        monitor = NSEvent.addLocalMonitorForEvents(matching: [
            .leftMouseDown, .leftMouseDragged, .mouseMoved,
            .rightMouseDown, .otherMouseDown,
            .scrollWheel, .keyDown, .keyUp, .flagsChanged,
        ]) { [weak self] event in
            guard let self else { return event }
            // A key equivalent can reach the app before AppKit assigns a window.
            let key = event.type == .keyDown || event.type == .keyUp || event.type == .flagsChanged
            guard event.window === self.window ||
                (key && event.window == nil && self.window.isKeyWindow) else { return event }
            return self.receive(event)
        }
        geometry("ready")
    }

    func applicationDidBecomeActive(_ notification: Notification) {
        window.makeKeyAndOrderFront(nil)
    }

    func windowDidBecomeKey(_ notification: Notification) { emit("focused") }
    func windowDidResignKey(_ notification: Notification) { emit("blurred") }
    func windowDidMove(_ notification: Notification) { geometry("geometry") }
    func windowDidChangeBackingProperties(_ notification: Notification) { geometry("geometry") }

    func windowWillClose(_ notification: Notification) {
        if let monitor { NSEvent.removeMonitor(monitor) }
        emit("closed")
        NSApp.terminate(nil)
    }

    // AXPress can invoke the button while the field editor still has focus.
    var testText: String { field.currentEditor()?.string ?? field.stringValue }

    @objc func save() { emit("save", ["text": testText]) }

    func controlTextDidChange(_ notification: Notification) {
        emit("edit", ["utf16Length": testText.utf16.count])
    }

    func point(_ location: NSPoint) -> [String: CGFloat] {
        ["x": location.x, "y": window.frame.height - location.y]
    }

    func geometry(_ name: String) {
        let frame = window.frame
        emit(name, [
            "frame": ["x": frame.minX, "y": CGDisplayBounds(CGMainDisplayID()).height - frame.maxY,
                      "width": frame.width, "height": frame.height],
            "scale": window.backingScaleFactor,
            "targets": [
                "field": point(field.convert(field.bounds.center, to: nil)),
                "button": point(button.convert(button.bounds.center, to: nil)),
                "drag": point(pad.convert(pad.start.center, to: nil)),
                "drop": point(pad.convert(pad.end.center, to: nil)),
                "scroll": point(pad.convert(pad.wheel.center, to: nil)),
            ],
        ])
    }

    func receive(_ event: NSEvent) -> NSEvent? {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        var info: [String: Any] = ["modifiers": mods.rawValue]
        switch event.type {
        case .keyDown, .keyUp, .flagsChanged:
            info["keyCode"] = event.keyCode
            emit(event.type == .keyDown ? "keyDown" : event.type == .keyUp ? "keyUp" : "flagsChanged", info)
            if event.type == .keyDown, mods == .command,
               event.charactersIgnoringModifiers?.lowercased() == "k" {
                emit("shortcut")
                return nil
            }
        default:
            info["point"] = point(event.locationInWindow)
            // The window can move while dragging. Compare the final drag
            // and release in the same coordinate system.
            if event.type == .leftMouseDragged || event.type == .leftMouseUp {
                let screen = window.convertPoint(toScreen: event.locationInWindow)
                info["screen"] = ["x": screen.x, "y": screen.y]
            }
            switch event.type {
            case .leftMouseDown, .rightMouseDown, .otherMouseDown:
                info["button"] = event.buttonNumber
                info["clickCount"] = event.clickCount
                emit("mouseDown", info)
            case .leftMouseUp, .rightMouseUp, .otherMouseUp:
                info["button"] = event.buttonNumber
                emit("mouseUp", info)
            case .leftMouseDragged:
                emit("mouseDragged", info)
                if counts["mouseDragged"] == 3 && CommandLine.arguments.contains("--interrupt") {
                    let origin = window.frame.origin
                    window.setFrameOrigin(NSPoint(x: origin.x + 12, y: origin.y))
                    emit("targetMoved")
                }
            case .mouseMoved: emit("mouseMoved", info)
            case .scrollWheel:
                info["dx"] = event.scrollingDeltaX
                info["dy"] = event.scrollingDeltaY
                emit("scrollWheel", info)
            default: break
            }
        }
        return event
    }

    func emit(_ event: String, _ fields: [String: Any] = [:]) {
        counts[event, default: 0] += 1
        status.stringValue = [("Clicks", "mouseDown"), ("Keys", "keyDown"), ("Saves", "save"),
                              ("Shortcuts", "shortcut"), ("Drops", "drop"), ("Scrolls", "scroll")]
            .map { "\($0.0) \(counts[$0.1, default: 0])" }.joined(separator: "     ")
        var record = fields
        record["event"] = event
        record["pid"] = ProcessInfo.processInfo.processIdentifier
        record["windowNumber"] = window.windowNumber
        record["counts"] = counts
        guard var line = try? JSONSerialization.data(withJSONObject: record, options: [.sortedKeys]) else {
            preconditionFailure("Invalid fixture record for \(event)")
        }
        line.append(0x0a)
        FileHandle.standardOutput.write(line)
    }
}

MainActor.assumeIsolated {
    let app = FixtureApplication.shared as! FixtureApplication
    app.setActivationPolicy(.accessory)
    let fixture = Fixture()
    app.delegate = fixture
    app.released = { [weak fixture] event in
        guard let fixture, event.window === fixture.window else { return }
        _ = fixture.receive(event)
    }
    withExtendedLifetime(fixture) { app.run() }
}
