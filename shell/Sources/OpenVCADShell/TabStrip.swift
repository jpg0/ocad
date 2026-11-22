import AppKit
import OpenVCADKit

enum TabColors {
    static let background = NSColor(hex: 0x313335)
    static let selected = NSColor.windowBackgroundColor
    static let separator = NSColor(hex: 0x1E1F22)
    static let accent = Badge.openvcad
    static let title = Darcula.foreground
    static let restingTitle = NSColor(hex: 0x9A9A9A)
}

final class TabStrip: NSView {
    static let height = 28.0
    static let inset = 6.0

    var onSelect: ((Document) -> Void)?
    var onClose: ((Document) -> Void)?

    private var tabs: [(document: Document, item: TabItemView)] = []
    private var selected: Document?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        build()
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        build()
    }

    override var isFlipped: Bool { true }

    func show(_ documents: [Document], selected: Document?) {
        var shown: [(document: Document, item: TabItemView)] = []
        for document in documents {
            let item = tabs.first { $0.document === document }?.item ?? TabItemView()
            if item.superview == nil {
                item.onSelect = { [weak self] in self?.onSelect?(document) }
                item.onClose = { [weak self] in self?.onClose?(document) }
                addSubview(item)
            }
            item.show(document, selected: document === selected)
            shown.append((document, item))
        }
        for tab in tabs where !shown.contains(where: { $0.item === tab.item }) {
            tab.item.removeFromSuperview()
        }
        tabs = shown
        self.selected = selected
        needsLayout = true
    }

    func refresh(_ document: Document) {
        guard let tab = tabs.first(where: { $0.document === document }) else { return }
        tab.item.show(document, selected: document === selected)
        needsLayout = true
    }

    override func draw(_ dirtyRect: NSRect) {
        TabColors.background.setFill()
        bounds.fill()
        TabColors.separator.setFill()
        NSRect(x: 0, y: bounds.maxY - 1, width: bounds.width, height: 1).fill()
    }

    override func layout() {
        super.layout()
        let widths = TabLayout.widths(
            fitting: tabs.map { Double($0.item.fittingWidth) },
            available: Double(bounds.width) - 2 * Self.inset)
        var x = Self.inset
        for (tab, width) in zip(tabs, widths) {
            let height = tab.document === selected ? bounds.height : bounds.height - 1
            tab.item.frame = NSRect(x: x, y: 0, width: width, height: height)
            x += width
        }
    }

    private func build() {
        wantsLayer = true
        layer?.masksToBounds = true
        setAccessibilityElement(true)
        setAccessibilityRole(.tabGroup)
    }
}

final class TabItemView: NSView {
    var onSelect: (() -> Void)?
    var onClose: (() -> Void)?

    private static let titleInset = 10.0
    private static let closeInset = 4.0
    private static let closeSize = 18.0
    private static let gap = 4.0

    private let titleField = TabTitleField(labelWithString: "")
    private let closeButton = NSButton()
    private var isSelected = false

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        build()
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        build()
    }

    override var isFlipped: Bool { true }

    var fittingWidth: CGFloat {
        titleField.intrinsicContentSize.width
            + Self.titleInset + Self.gap + Self.closeSize + Self.closeInset
    }

    func show(_ document: Document, selected: Bool) {
        isSelected = selected
        titleField.stringValue = document.title
        titleField.textColor = selected ? TabColors.title : TabColors.restingTitle
        toolTip = document.name
        closeButton.toolTip = "Close “\(document.name)”"
        closeButton.setAccessibilityLabel("Close “\(document.name)”")
        setAccessibilityLabel(document.title)
        setAccessibilityValue(selected ? 1 : 0)
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        (isSelected ? TabColors.selected : TabColors.background).setFill()
        bounds.fill()
        guard isSelected else { return }
        TabColors.accent.setFill()
        NSRect(x: 0, y: 0, width: bounds.width, height: 2).fill()
    }

    override func mouseDown(with event: NSEvent) {
        onSelect?()
    }

    override func accessibilityPerformPress() -> Bool {
        onSelect?()
        return true
    }

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: .pointingHand)
    }

    @objc private func close() {
        onClose?()
    }

    private func build() {
        setAccessibilityElement(true)
        setAccessibilityRole(.radioButton)

        titleField.maximumNumberOfLines = 1
        titleField.lineBreakMode = .byTruncatingMiddle
        titleField.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        titleField.setAccessibilityHidden(true)
        titleField.translatesAutoresizingMaskIntoConstraints = false
        addSubview(titleField)

        closeButton.image = NSImage(
            systemSymbolName: "xmark", accessibilityDescription: "Close Tab")
        closeButton.imagePosition = .imageOnly
        closeButton.isBordered = false
        closeButton.contentTintColor = TabColors.restingTitle
        closeButton.setButtonType(.momentaryChange)
        closeButton.target = self
        closeButton.action = #selector(close)
        closeButton.translatesAutoresizingMaskIntoConstraints = false
        addSubview(closeButton)

        NSLayoutConstraint.activate([
            titleField.leadingAnchor.constraint(equalTo: leadingAnchor, constant: Self.titleInset),
            titleField.centerYAnchor.constraint(equalTo: centerYAnchor),
            titleField.trailingAnchor.constraint(
                lessThanOrEqualTo: closeButton.leadingAnchor, constant: -Self.gap),
            closeButton.trailingAnchor.constraint(
                equalTo: trailingAnchor, constant: -Self.closeInset),
            closeButton.centerYAnchor.constraint(equalTo: centerYAnchor),
            closeButton.widthAnchor.constraint(equalToConstant: Self.closeSize),
            closeButton.heightAnchor.constraint(equalToConstant: Self.closeSize),
        ])
    }
}

final class TabTitleField: NSTextField {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
