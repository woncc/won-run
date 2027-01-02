import AppKit
import Carbon

private typealias Record = [String: Any]
private func core(_ op: String, _ arg: String = "") -> Any {
  let data = Data(String(cString: wr_call(op, arg)).utf8)
  return (try? JSONSerialization.jsonObject(with: data, options: .fragmentsAllowed)) ?? NSNull()
}
private let smoke = CommandLine.arguments.contains("--smoke")
private let accent = NSColor(srgbRed: 0.95, green: 0.39, blue: 0.05, alpha: 1)
private var launcher: Launcher!
@_cdecl("wr_wake") public func wakeApp() {
  DispatchQueue.main.async { launcher?.receive(core("poll")) }
}
@_cdecl("wr_main") public func mainApp() {
  autoreleasepool {
    let app = NSApplication.shared
    app.setActivationPolicy(.accessory)
    launcher = Launcher()
    app.delegate = launcher
    app.run()
  }
}

private final class Panel: NSPanel {
  override var canBecomeKey: Bool { true }
  override func sendEvent(_ event: NSEvent) {
    if event.type == .keyDown, event.modifierFlags.intersection([.command, .option, .control, .shift]).isEmpty,
      let n = Int(event.charactersIgnoringModifiers ?? ""), n > 0, launcher.canPick(n - 1) {
      launcher.execute(n - 1)
      return
    }
    super.sendEvent(event)
  }
  override func performKeyEquivalent(with event: NSEvent) -> Bool {
    let key = event.charactersIgnoringModifiers ?? ""
    let flags = event.modifierFlags.intersection([.command, .option, .control, .shift])
    if key.lowercased() == "c", flags == [.command] || flags == [.command, .shift],
      launcher.copyResult(link: flags.contains(.shift)) { return true }
    if event.modifierFlags.contains(.control), let n = Int(key), n > 0, !launcher.composing {
      launcher.execute(n - 1)
      return true
    }
    return super.performKeyEquivalent(with: event)
  }
}
private final class Launcher: NSObject, NSApplicationDelegate, NSSearchFieldDelegate,
  NSTableViewDelegate, NSTableViewDataSource
{
  lazy var panel = Panel(
    contentRect: NSMakeRect(0, 0, 634, 330), styleMask: [.borderless, .nonactivatingPanel],
    backing: .buffered, defer: false)
  lazy var field = NSSearchField()
  lazy var slot = NSButton()
  lazy var table = NSTableView()
  lazy var scroll = NSScrollView()
  lazy var hint = NSTextField(labelWithString: "")
  lazy var logo = NSImageView()
  let status = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
  var rows = [[String]](), quick: [String]?
  var selection = -1, seq = -1
  var remote = false
  var note = ""
  func canPick(_ i: Int) -> Bool {
    remote && !composing && seq >= 0 && rows.indices.contains(i) && rows[i][1] == "remote"
  }
  func copyResult(link: Bool) -> Bool {
    guard canPick(selection) else { return false }
    let row = rows[selection]
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(link || row[3].isEmpty ? row[2] : row[3], forType: .string)
    return true
  }
  var hotkeys = [EventHotKeyRef]()
  var config = Record()
  var previous: TISInputSource?
  var metadata: NSMetadataQuery?
  var observer: NSObjectProtocol?
  var pending: DispatchWorkItem?
  var composing: Bool { (field.currentEditor() as? NSTextView)?.hasMarkedText() == true }
  var base: URL = {
    let fm = FileManager.default
    if smoke { return fm.temporaryDirectory.appendingPathComponent(UUID().uuidString) }
    return fm.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("WonRun")
  }()
  func applicationDidFinishLaunching(_ notification: Notification) {
    if !smoke, let id = Bundle.main.bundleIdentifier {
      let wake = Notification.Name(id + ".showLauncher")
      let center = DistributedNotificationCenter.default()
      if let other = NSRunningApplication.runningApplications(withBundleIdentifier: id)
        .first(where: { $0.processIdentifier != getpid() && !$0.isTerminated })
      {
        if !CommandLine.arguments.contains("-min") {
          center.postNotificationName(
            wake, object: String(other.processIdentifier),
            userInfo: nil, deliverImmediately: true)
        }
        exit(0)
      }
      center.addObserver(
        self, selector: #selector(requestOpen(_:)), name: wake,
        object: String(getpid()), suspensionBehavior: .deliverImmediately)
    }
    if smoke {
      try! FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
      try!
        "[Config]\nConfigVersion=2\nSearchDebounceMs=8\nSpotlight=0\n[Files]\nMode=normal\nRoots=\(base.path)/samples\n[Aliases]\nSafari=ss\n"
        .write(to: base.appendingPathComponent("WonRun.ini"), atomically: true, encoding: .utf8)
      try! FileManager.default.createDirectory(
        at: base.appendingPathComponent("samples"), withIntermediateDirectories: true)
      try! "test".write(
        to: base.appendingPathComponent("samples/wrnative7391.txt"), atomically: true,
        encoding: .utf8)
    }
    config = core("init", base.path) as? Record ?? [:]
    if let error = config["error"] as? String {
      if !smoke {
        let a = NSAlert()
        a.messageText = error
        a.runModal()
      }
      exit(1)
    }
    let icon = NSApp.applicationIconImage!
    status.button?.image = NSImage(size: NSMakeSize(18, 18), flipped: false) { rect in
      icon.draw(in: rect)
      return true
    }
    let menu = NSMenu()
    for (label, action) in [
      ("打开 WonRun", #selector(requestOpen(_:))), ("上次运行", #selector(last)),
      ("编辑配置和别名…", #selector(edit)),
      ("重新加载配置与应用", #selector(reload)), ("退出 WonRun", #selector(quit)),
    ] {
      let item = menu.addItem(withTitle: label, action: action, keyEquivalent: "")
      item.target = self
    }
    status.menu = menu
    if smoke {
      setup()
      test()
      return
    }
    register()
    if !CommandLine.arguments.contains("-min") {
      requestOpen(nil)
    }
  }
  func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool
  {
    if !smoke { requestOpen(nil) }
    return false
  }
  // Let AppKit finish dismissing the menu before acquiring keyboard focus.
  @objc private func requestOpen(_ sender: Any?) {
    RunLoop.main.perform(inModes: [.default]) { self.showLauncher() }
  }
  var prepared = false
  func setup() {
    prepared = true
    panel.isFloatingPanel = true
    panel.level = .floating
    panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .transient]
    panel.hidesOnDeactivate = false
    panel.isOpaque = false
    panel.backgroundColor = .clear
    panel.hasShadow = true
    panel.isMovableByWindowBackground = true
    let view = NSView()
    view.wantsLayer = true
    view.layer?.cornerRadius = 16
    view.layer?.masksToBounds = true
    view.layer?.backgroundColor = NSColor.windowBackgroundColor.cgColor
    panel.contentView = view
    logo.image = NSApp.applicationIconImage
    field.placeholderString = "搜索应用、文件或输入算式"
    field.font = .systemFont(ofSize: 21)
    field.focusRingType = .none
    field.delegate = self
    slot.isBordered = false
    slot.alignment = .left
    slot.font = .systemFont(ofSize: 16, weight: .medium)
    slot.target = self
    slot.action = #selector(clickQuick)
    slot.wantsLayer = true
    slot.layer?.cornerRadius = 8
    let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("results"))
    column.width = 600
    table.addTableColumn(column)
    table.columnAutoresizingStyle = .lastColumnOnlyAutoresizingStyle
    table.headerView = nil
    table.delegate = self
    table.dataSource = self
    table.style = .plain
    table.intercellSpacing = .zero
    table.backgroundColor = .clear
    table.selectionHighlightStyle = .none
    table.target = self
    table.action = #selector(clickRow)
    scroll.documentView = table
    scroll.hasVerticalScroller = true
    scroll.autohidesScrollers = true
    scroll.drawsBackground = false
    hint.font = .systemFont(ofSize: 12)
    hint.textColor = .secondaryLabelColor
    for v in [logo, field, slot, scroll, hint] as [NSView] { view.addSubview(v) }
    panel.initialFirstResponder = field
    NotificationCenter.default.addObserver(
      self, selector: #selector(resigned), name: NSWindow.didResignKeyNotification, object: panel)
    let main = NSMenu()
    let edit = NSMenu()
    main.addItem(NSMenuItem())
    main.items[0].submenu = edit
    for (title, sel, key) in [
      ("剪切", "cut:", "x"), ("复制", "copy:", "c"), ("粘贴", "paste:", "v"), ("全选", "selectAll:", "a"),
    ] { edit.addItem(withTitle: title, action: NSSelectorFromString(sel), keyEquivalent: key) }
    NSApp.mainMenu = main
    layout(false)
  }
  func register() {
    var event = EventTypeSpec(
      eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
    InstallEventHandler(
      GetApplicationEventTarget(),
      { _, e, _ in
        var id = EventHotKeyID()
        guard
          GetEventParameter(
            e, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID), nil,
            MemoryLayout<EventHotKeyID>.size, nil, &id) == noErr
        else { return OSStatus(eventNotHandledErr) }
        if id.id == 1 { launcher.toggle() } else { launcher.last() }
        return noErr
      }, 1, &event, nil, nil)
    bind()
  }
  func bind() {
    for ref in hotkeys { UnregisterEventHotKey(ref) }
    hotkeys.removeAll()
    var failed = [String]()
    for (i, key) in ["hot", "last"].enumerated() {
      guard let pair = config[key] as? [Int] else {
        failed.append(key)
        continue
      }
      var mods = 0
      for (bit, flag) in [(1, optionKey), (2, controlKey), (4, shiftKey), (8, cmdKey)]
      where pair[0] & bit != 0 { mods |= flag }
      var ref: EventHotKeyRef?
      let id = EventHotKeyID(signature: 0x5752_554E, id: UInt32(i + 1))
      if RegisterEventHotKey(
        UInt32(pair[1]), UInt32(mods), id, GetApplicationEventTarget(), 0, &ref) == noErr, let ref
      {
        hotkeys.append(ref)
      } else {
        failed.append(key)
      }
    }
    if ProcessInfo.processInfo.environment["WONRUN_DIAGNOSTICS"] == "1" {
      fputs("registered hotkeys: \(hotkeys.count)\n", stderr)
    }
    status.button?.toolTip = failed.isEmpty ? "WonRun" : "快捷键未注册 " + failed.joined(separator: ", ")
  }
  @objc func edit() { NSWorkspace.shared.open(base.appendingPathComponent("WonRun.ini")) }
  @objc func reload() {
    hide()
    if let fresh = core("init", base.path) as? Record, fresh["ini"] != nil {
      config = fresh
      bind()
    } else {
      NSSound.beep()
    }
  }
  @objc func quit() {
    hide()
    NSApp.terminate(nil)
  }
  @objc func last() { if let path = core("last") as? String, !path.isEmpty { open(path) } }
  func toggle() {
    if prepared && !NSApp.isHidden && panel.isKeyWindow && panel.occlusionState.contains(.visible) {
      hide()
    } else {
      requestOpen(nil)
    }
  }
  private func showLauncher() {
    if !prepared { setup() }
    let fresh = !panel.isVisible
    if NSApp.isHidden { NSApp.unhideWithoutActivation() }
    if fresh {
      field.stringValue = ""
      search()
    }
    let screen =
      NSScreen.screens.first { $0.frame.contains(NSEvent.mouseLocation) } ?? NSScreen.main
    if let f = screen?.visibleFrame {
      panel.setFrameTopLeftPoint(NSPoint(x: f.midX - 317, y: f.midY + f.height * 0.29))
    }
    // An accessory app can still be in the background when Carbon invokes us.
    panel.orderFrontRegardless()
    panel.makeKeyAndOrderFront(nil)
    if field.currentEditor() == nil || panel.firstResponder !== field.currentEditor() {
      panel.makeFirstResponder(field)
    }
    if fresh, previous == nil, config["english"] as? Bool == true,
      let english = TISCopyCurrentASCIICapableKeyboardLayoutInputSource()?.takeRetainedValue()
    {
      previous = TISCopyCurrentKeyboardInputSource()?.takeRetainedValue()
      TISSelectInputSource(english)
    }
  }
  @objc func resigned() {
    // Menu tracking and reopening can transiently move focus away from the panel.
    RunLoop.main.perform(inModes: [.default]) {
      if self.panel.isVisible && !self.panel.isKeyWindow { self.hide() }
    }
  }
  func hide() {
    if let previous {
      TISSelectInputSource(previous)
      self.previous = nil
    }
    cancelMetadata()
    seq = -1
    if prepared { panel.orderOut(nil) }
  }
  func controlTextDidChange(_ notification: Notification) {
    if composing {
      seq = -1
      cancelMetadata()
      return
    }
    search()
  }
  func search() {
    cancelMetadata()
    let request = core("query", field.stringValue) as! Record
    seq = request["seq"] as! Int
    remote = request["remote"] as? Bool == true
    note = ""
    if remote { hint.stringValue = "正在搜索…" }
    rows = []
    quick = nil
    selection = -1
    table.reloadData()
    slot.isHidden = true
    if let term = request["spot"] as? String, !term.isEmpty {
      let task = DispatchWorkItem { [weak self] in
        self?.spotlight(term, request["dir"] as? Bool == true)
      }
      pending = task
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.14, execute: task)
    }
  }
  func cancelMetadata() {
    pending?.cancel()
    pending = nil
    if let observer {
      NotificationCenter.default.removeObserver(observer)
      self.observer = nil
    }
    if let m = metadata {
      m.stop()
      metadata = nil
    }
  }
  func spotlight(_ term: String, _ dirs: Bool) {
    if quick?.dropFirst().first == "copy" { return }
    let m = NSMetadataQuery()
    m.searchScopes = [NSMetadataQueryLocalComputerScope]
    m.predicate = NSPredicate(format: "%K CONTAINS[cd] %@", NSMetadataItemFSNameKey, term)
    metadata = m
    let current = seq
    observer = NotificationCenter.default.addObserver(
      forName: .NSMetadataQueryDidFinishGathering, object: m, queue: .main
    ) { [weak self, weak m] _ in
      guard let self, let m, self.metadata === m, current == self.seq else { return }
      m.disableUpdates()
      var paths = [String]()
      for i in 0..<min(600, m.resultCount) {
        if let item = m.result(at: i) as? NSMetadataItem,
          let path = item.value(forAttribute: NSMetadataItemPathKey) as? String,
          !dirs
            || (try? URL(fileURLWithPath: path).resourceValues(forKeys: [.isDirectoryKey])
              .isDirectory) == true
        {
          paths.append(path)
        }
        if paths.count == 50 { break }
      }
      self.cancelMetadata()
      let bytes = try! JSONSerialization.data(withJSONObject: [current, paths] as [Any])
      self.receive(core("spot", String(decoding: bytes, as: UTF8.self)))
    }
    m.start()
  }
  func receive(_ value: Any) {
    guard let result = value as? Record, result["seq"] as? Int == seq, !composing else { return }
    note = result["note"] as? String ?? ""
    let first = rows.isEmpty && quick == nil
    rows = result["rows"] as? [[String]] ?? []
    quick = result["quick"] as? [String]
    if first { selection = quick == nil ? 0 : -1 }
    layout(result["expand"] as? Bool == true)
    if smoke { check() }
  }
  func layout(_ expand: Bool) {
    let h: CGFloat = expand ? 390 : 316
    let frame = panel.frame
    panel.setFrame(NSMakeRect(frame.minX, frame.maxY - h, 634, h), display: false)
    logo.frame = NSMakeRect(17, h - 48, 32, 32)
    field.frame = NSMakeRect(61, h - 50, 555, 36)
    slot.frame = NSMakeRect(15, h - 102, 604, 38)
    slot.isHidden = quick == nil
    let top = h - (quick == nil ? 62 : 109)
    scroll.frame = NSMakeRect(15, 36, 604, top - 36)
    hint.frame = NSMakeRect(22, 10, 590, 17)
    hint.stringValue = "\(rows.count) 项     ↑ ↓ 选择    ↩ 确认    ⌃ 1–9 快选    esc 隐藏"
    if remote {
      hint.stringValue = note.isEmpty
        ? "\(rows.count) 项    ↑ ↓ 选择    ⌘C 摘要    ⇧⌘C 链接    ↩ 或数字打开    esc 隐藏"
        : note
    }
    refresh()
  }
  func refresh() {
    slot.title = "   " + (quick?.first ?? "")
    slot.contentTintColor = accent
    slot.layer?.backgroundColor = accent.withAlphaComponent(selection == -1 ? 0.18 : 0.05).cgColor
    table.reloadData()
    if rows.indices.contains(selection) {
      table.scrollRowToVisible(selection)
    } else if !rows.isEmpty {
      table.scrollRowToVisible(0)
    }
  }
  func numberOfRows(in tableView: NSTableView) -> Int { rows.count }
  func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
    rows[row][1] == "file" || rows[row][1] == "remote" ? 54 : 34
  }
  func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row i: Int) -> NSView? {
    let row = rows[i]
    let document = row[1] == "remote"
    let file = row[1] == "file" || document
    let cell = NSView(frame: NSMakeRect(0, 0, 600, file ? 54 : 34))
    cell.wantsLayer = true
    cell.layer?.cornerRadius = 7
    if selection == i { cell.layer?.backgroundColor = accent.withAlphaComponent(0.15).cgColor }
    func label(
      _ text: String, _ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ size: CGFloat,
      _ color: NSColor
    ) {
      let l = NSTextField(labelWithString: text)
      l.font = .systemFont(ofSize: size)
      l.textColor = color
      l.lineBreakMode = document ? .byTruncatingTail : .byTruncatingMiddle
      l.frame = NSMakeRect(x, y, width, 21)
      cell.addSubview(l)
    }
    label(
      i < 9 ? "\(i+1)" : "", 9, file ? 16 : 6, 21, 13,
      selection == i ? accent : .secondaryLabelColor)
    if document {
      label(row[0], 36, 28, 551, 15, .labelColor)
      label(row[3], 36, 4, 551, 13, .secondaryLabelColor)
      return cell
    }
    let icon = NSImageView(frame: NSMakeRect(34, file ? 15 : 5, 24, 24))
    icon.image = NSWorkspace.shared.icon(forFile: row[2])
    cell.addSubview(icon)
    label(row[0], 69, file ? 28 : 7, 511, 15, .labelColor)
    if file {
      label((row[2] as NSString).deletingLastPathComponent, 69, 3, 511, 12, .secondaryLabelColor)
    }
    return cell
  }
  @objc func clickQuick() { execute(-1) }
  @objc func clickRow() { if table.clickedRow >= 0 { execute(table.clickedRow) } }
  func execute(_ i: Int) {
    guard !composing, seq >= 0 else { return }
    if i == -1, let q = quick {
      switch q[1] {
      case "copy":
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(q[2], forType: .string)
        hide()
      case "error": NSSound.beep()
      default: open(q[2])
      }
    } else if rows.indices.contains(i) {
      open(rows[i][2], record: rows[i][1] != "remote")
    }
  }
  func open(_ path: String, record: Bool = true) {
    guard let target = path.hasPrefix("/") ? URL(fileURLWithPath: path) : URL(string: path) else {
      return
    }
    if NSWorkspace.shared.open(target) {
      if record { _ = core("record", path) }
      hide()
    } else {
      NSSound.beep()
    }
  }
  func control(_ control: NSControl, textView: NSTextView, doCommandBy cmd: Selector) -> Bool {
    guard !textView.hasMarkedText() else { return false }
    switch cmd {
    case #selector(NSResponder.insertNewline(_:)): execute(selection)
    case #selector(NSResponder.cancelOperation(_:)): hide()
    case #selector(NSResponder.moveUp(_:)), #selector(NSResponder.moveDown(_:)):
      let start = quick == nil ? 0 : -1
      let count = rows.count - start
      if count > 0 {
        selection =
          start
          + (selection - start + count + (cmd == #selector(NSResponder.moveDown(_:)) ? 1 : -1))
          % count
        refresh()
      }
    default: return false
    }
    return true
  }
  // Offscreen smoke mode uses its own profile and never registers global shortcuts.
  var step = 0, started = 0.0, samples = [Double]()
  func test() {
    print("apps", config["apps"] ?? 0)
    DispatchQueue.main.asyncAfter(deadline: .now() + 20) {
      try? FileManager.default.removeItem(at: self.base)
      exit(2)
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 1) { self.next() }
  }
  func next() {
    if step == 45 {
      field.stringValue = "e: Safari.app"
      started = ProcessInfo.processInfo.systemUptime
      search()
      spotlight("Safari.app", false)
      return
    }
    field.stringValue =
      step == 0 ? "0.1+0.2" : step % 2 == 1 ? "e: wrnative7391" : (step % 4 == 2 ? "SS" : "Safari")
    started = ProcessInfo.processInfo.systemUptime
    search()
  }
  func check() {
    guard started > 0 else { return }
    if step == 45 {
      guard rows.contains(where: { $0.last?.hasSuffix("/Safari.app") == true }) else { return }
      print("Spotlight OK")
      try? FileManager.default.removeItem(at: base)
      exit(0)
    }
    if step == 0 {
      guard quick?.last == "0.3" else { return }
    } else if step % 2 == 1 {
      guard rows.first?.first == "wrnative7391.txt" else { return }
    } else if step % 4 == 2 {
      guard quick?.last?.hasSuffix("/Safari.app") == true, selection == -1,
        !rows.contains(where: { $0.last?.hasSuffix("/Safari.app") == true })
      else { return }
      if step == 2 && !rows.isEmpty {
        let editor = NSTextView()
        _ = control(field, textView: editor, doCommandBy: #selector(NSResponder.moveDown(_:)))
        precondition(selection == 0)
        _ = control(field, textView: editor, doCommandBy: #selector(NSResponder.moveUp(_:)))
        precondition(selection == -1)
      }
    } else if !(quick?.last?.hasSuffix("Safari.app") ?? false)
      && !rows.contains(where: { $0.last?.hasSuffix("Safari.app") == true })
    {
      return
    }
    panel.contentView?.layoutSubtreeIfNeeded()
    if step > 4 { samples.append((ProcessInfo.processInfo.systemUptime - started) * 1000) }
    if let dir = ProcessInfo.processInfo.environment["WONRUN_SMOKE_DIR"], step < 3,
      let v = panel.contentView, let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds)
    {
      v.cacheDisplay(in: v.bounds, to: rep)
      try? rep.representation(using: .png, properties: [:])?.write(
        to: URL(fileURLWithPath: dir + "/\(step).png"))
    }
    started = 0
    step += 1
    if step == 45 {
      samples.sort()
      print("OK 40 searches median_ms", (samples[19] + samples[20]) / 2, "p95_ms", samples[37])
      if ProcessInfo.processInfo.environment["WONRUN_SPOT_TEST"] == "1" {
        self.next()
        return
      }
      try? FileManager.default.removeItem(at: base)
      exit(0)
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
  }
}
