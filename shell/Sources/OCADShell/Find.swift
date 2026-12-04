import AppKit

enum FindBar {
    static func configure(_ textView: EditorTextView) {
        textView.usesFindBar = true
        textView.isIncrementalSearchingEnabled = true
    }

    static func focus(_ textView: NSTextView) {
        guard let window = textView.window else { return }
        window.makeFirstResponder(textView)
    }

    static func editMenuItems() -> [NSMenuItem] {
        [.separator(), findItem()]
    }

    private static func findItem() -> NSMenuItem {
        let submenu = NSMenu(title: "Find")
        submenu.addItem(item("Find…", .showFindInterface, key: "f"))
        submenu.addItem(item(
            "Find and Replace…", .showReplaceInterface, key: "f",
            modifiers: [.command, .option]))
        submenu.addItem(.separator())
        submenu.addItem(item("Find Next", .nextMatch, key: "g"))
        submenu.addItem(item(
            "Find Previous", .previousMatch, key: "g", modifiers: [.command, .shift]))
        submenu.addItem(.separator())
        submenu.addItem(item("Use Selection for Find", .setSearchString, key: "e"))
        let find = NSMenuItem(title: "Find", action: nil, keyEquivalent: "")
        find.submenu = submenu
        return find
    }

    private static func item(
        _ title: String, _ action: NSTextFinder.Action, key: String,
        modifiers: NSEvent.ModifierFlags = .command
    ) -> NSMenuItem {
        let item = NSMenuItem(
            title: title, action: #selector(NSResponder.performTextFinderAction(_:)),
            keyEquivalent: key)
        item.keyEquivalentModifierMask = modifiers
        item.tag = action.rawValue
        return item
    }
}
