import AppKit
import ApplicationServices

guard AXIsProcessTrusted() else {
  print("Requires existing macOS Accessibility access for the test terminal.")
  exit(1)
}
let pid = Int32(CommandLine.arguments[1])!
let app = AXUIElementCreateApplication(pid)
func attr(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
  var value: CFTypeRef?
  guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else {
    return nil
  }
  return value
}
func text(_ element: AXUIElement, _ key: String) -> String { attr(element, key) as? String ?? "" }
func traverse(_ element: AXUIElement, _ depth: Int = 0, _ visit: (AXUIElement, Int) -> Bool)
  -> AXUIElement?
{
  guard depth < 32 else { return nil }
  if visit(element, depth) { return element }
  for child in attr(element, "AXChildren") as? [AXUIElement] ?? [] {
    if let found = traverse(child, depth + 1, visit) { return found }
  }
  return nil
}
func find(_ test: (AXUIElement) -> Bool) -> AXUIElement? {
  let until = Date().addingTimeInterval(10)
  repeat {
    for window in attr(app, "AXWindows") as? [AXUIElement] ?? [] {
      if let found = traverse(window, 0, { element, _ in test(element) }) { return found }
    }
    usleep(20000)
  } while Date() < until
  return nil
}
_ = AXUIElementSetAttributeValue(app, "AXManualAccessibility" as CFString, kCFBooleanTrue)
_ = AXUIElementSetAttributeValue(app, "AXEnhancedUserInterface" as CFString, kCFBooleanTrue)
func fail(_ message: String) -> Never {
  print("failed:", message)
  exit(1)
}
func control(_ role: String, _ label: String, focused: Bool = false) -> AXUIElement {
  guard
    let item = find({ e in
      text(e, "AXRole") == role
        && ["AXTitle", "AXValue", "AXDescription", "AXDOMIdentifier"].contains {
          text(e, $0) == label
        } && (!focused || attr(e, "AXFocused") as? Bool == true)
    })
  else { fail("missing \(role) \(label) focused=\(focused)") }
  return item
}
func press(_ e: AXUIElement) {
  _ = AXUIElementSetAttributeValue(e, "AXFocused" as CFString, kCFBooleanTrue)
  guard AXUIElementPerformAction(e, "AXPress" as CFString) == .success else { fail("AXPress") }
}
func requireDraft(_ value: String) {
  _ = control("AXTextArea", value)
}
let phase = CommandLine.arguments[2]
let archivedRequest = (0..<700).map { "\($0): Verify the linked review.\n" }.joined()
func checkpoint(_ label: String) {
  print(label)
  fflush(stdout)
  guard readLine() == "continue" else { fail("coordinator stopped") }
}
if phase == "renderer" || phase == "frames" {
  requireDraft("Saved outline")
  checkpoint("ready")
  guard let target = NSRunningApplication(processIdentifier: pid),
    target.bundleIdentifier == "com.ririnto.agentdesk.wkcheck", CGPreflightPostEventAccess()
  else { fail("Requires existing event access and the test-only bundle") }
  func focus(_ item: AXUIElement) {
    guard AXUIElementSetAttributeValue(item, "AXFocused" as CFString, kCFBooleanTrue) == .success,
      find({ CFEqual($0, item) && attr($0, "AXFocused") as? Bool == true }) != nil
    else { fail("Control did not take keyboard focus") }
  }
  func space() -> UInt64 {
    guard !target.isActive else { fail("Test app took foreground activation") }
    var start: UInt64 = 0
    for down in [true, false] {
      guard let event = CGEvent(keyboardEventSource: nil, virtualKey: 49, keyDown: down)
      else { fail("Cannot create Space event") }
      event.flags = []
      if down { start = mach_absolute_time() }
      event.postToPid(pid)
    }
    return start
  }
  let preference = CommandLine.arguments[4]
  let backend = preference == "Off" ? "SVG" : "WebGL 2"
  _ = control("AXStaticText", backend)
  let graph = control("AXGroup", "Topology worktrees")
  var nodes = [String: AXUIElement]()
  _ = traverse(graph) { node, _ in
    if text(node, "AXRole") == "AXCheckBox" {
      nodes[text(node, "AXDescription")] = node
    }
    return false
  }
  guard nodes.count == 8, let main = nodes["coast main"] else {
    fail("incomplete topology: \(nodes.keys)")
  }
  #if WINDOW_FRAMES
    guard let review = nodes["review verify"] else { fail("Missing review worktree") }
    let frames = WindowFrames()
    frames.start(target: target)
    press(main)
    requireDraft("coast default")
    focus(main)
    frames.expect(main)
    press(review)
    requireDraft("Saved outline")
  #endif
  focus(main)
  #if WINDOW_FRAMES
    let selection = frames.measure("topology", key: space)
    requireDraft("coast default")
  #else
    func accessible(_ verify: () -> Void) -> Double {
      let clock = ProcessInfo.processInfo
      let start = clock.systemUptime
      _ = space()
      verify()
      return (clock.systemUptime - start) * 1000
    }
    let selection = accessible { requireDraft("coast default") }
  #endif
  press(control("AXButton", "Refresh"))
  press(control("AXDisclosureTriangle", "Activity timeline"))
  _ = control("AXStaticText", "Worktree opened")
  _ = control("AXStaticText", "Sample 7")
  let filters = control("AXGroup", "Activity source")
  func filter(_ name: String) -> AXUIElement {
    guard
      let item = traverse(
        filters, 0,
        { e, _ in
          text(e, "AXDescription") == name || text(e, "AXTitle") == name
        })
    else { fail("missing filter \(name)") }
    return item
  }
  #if WINDOW_FRAMES
    press(filter("Git"))
    _ = control("AXStaticText", "Seed")
    frames.expect(control("AXStaticText", "Sample 7"))
  #endif
  let workspace = filter("Workspace")
  press(workspace)
  guard
    find({ node in
      CFEqual(node, workspace) && attr(node, "AXValue") as? Int == 1
    }) != nil
  else { fail("workspace filter not selected") }
  guard traverse(app, 0, { node, _ in text(node, "AXValue") == "Seed" }) == nil else {
    fail("Git rows still visible in workspace filter")
  }
  focus(filter("Git"))
  #if WINDOW_FRAMES
    let timeline = frames.measure("timeline", key: space)
    frames.stop()
    _ = control("AXStaticText", "Seed")
  #else
    let timeline = accessible { _ = control("AXStaticText", "Seed") }
  #endif
  for i in 1...7 { _ = control("AXStaticText", "Sample \(i)") }
  if phase == "renderer" { checkpoint("loaded") }
  press(control("AXCheckBox", "review verify"))
  requireDraft("Saved outline")
  #if WINDOW_FRAMES
    let prefix = "Canvas evidence: "
    guard let report = find({ text($0, "AXValue").hasPrefix(prefix) }) else {
      fail("Missing context observer")
    }
    let canvas = String(text(report, "AXValue").dropFirst(prefix.count))
  #endif
  press(control("AXPopUpButton", "Settings"))
  guard text(control("AXPopUpButton", "Hardware acceleration"), "AXValue") == preference else {
    fail("unexpected preference")
  }
  #if WINDOW_FRAMES
    print(selection.ms, timeline.ms, selection.gap, timeline.gap, canvas)
  #else
    print(selection, timeline, backend.replacingOccurrences(of: " ", with: ""))
  #endif
} else if phase == "blank" {
  let settings = control("AXPopUpButton", "Settings")
  checkpoint("ready")
  press(settings)
  let check = control("AXButton", "Check agent launchers")
  press(check)
  _ = control("AXStaticText", CommandLine.arguments[3])
  checkpoint("found")
  press(control("AXButton", "Check agent launchers", focused: true))
  guard
    find({ e in
      guard
        text(e, "AXDescription") == "Launcher evidence" || text(e, "AXTitle") == "Launcher evidence"
      else { return false }
      var missing = 0
      _ = traverse(
        e, 0,
        { node, _ in
          if text(node, "AXRole") == "AXStaticText" && text(node, "AXValue") == "Not found on PATH"
          {
            missing += 1
          }
          return false
        })
      return missing == 4
    }) != nil
  else { fail("launcher removal not observed") }
  _ = control("AXButton", "Check agent launchers", focused: true)
  print("found then missing; retained focus")
} else if phase == "archive" {
  requireDraft("review default")
  checkpoint("ready")
  press(control("AXCheckBox", "Sessions"))
  let agent = control("AXTextField", "Agent label")
  _ = AXUIElementSetAttributeValue(agent, "AXFocused" as CFString, kCFBooleanTrue)
  guard AXUIElementSetAttributeValue(agent, "AXValue" as CFString, "Notes" as CFString) == .success
  else { fail("agent label") }
  _ = control("AXTextField", "Notes")
  press(control("AXButton", "Start MCP session"))
  press(control("AXButton", "Use workspace draft"))
  let editor = control("AXTextArea", "review default")
  _ = AXUIElementSetAttributeValue(editor, "AXFocused" as CFString, kCFBooleanTrue)
  guard
    AXUIElementSetAttributeValue(editor, "AXValue" as CFString, archivedRequest as CFString)
      == .success
  else { fail("edit session request") }
  requireDraft(archivedRequest)
  press(control("AXButton", "Archive and close"))
  _ = control("AXButton", "Cancel", focused: true)
  press(control("AXButton", "Archive and close"))
  _ = control("AXStaticText", "Compression verified.")
  print("verified compression before restart")
} else if phase == "restore" {
  requireDraft("review default")
  checkpoint("ready")
  press(control("AXCheckBox", "Sessions"))
  press(control("AXButton", "Session history"))
  func selectRecord() {
    guard
      let record = find({ node in
        text(node, "AXRole") == "AXCheckBox"
          && ["AXTitle", "AXDescription"].contains { text(node, $0).hasPrefix("Notes") }
      })
    else { fail("saved row") }
    press(record)
  }
  selectRecord()
  press(control("AXButton", "Unarchive"))
  _ = control("AXCheckBox", "Restored · 1")
  selectRecord()
  press(control("AXButton", "Continue in new session"))
  requireDraft(archivedRequest)
  print("verified archived request after restart and continued in a new session")
} else if phase == "confirm" {
  requireDraft("Saved outline")
  checkpoint("ready")
  press(control("AXDisclosureTriangle", "Session drafts · Coastal notes"))
  let delete = control("AXButton", "Delete draft")
  let draft = control("AXTextArea", "Saved outline")
  _ = AXUIElementSetAttributeValue(draft, "AXFocused" as CFString, kCFBooleanTrue)
  guard
    AXUIElementSetAttributeValue(draft, "AXValue" as CFString, "Unsaved outline" as CFString)
      == .success
  else { fail("set value") }
  requireDraft("Unsaved outline")
  press(delete)
  let cancel = control("AXButton", "Cancel", focused: true)
  press(cancel)
  _ = control("AXButton", "Delete draft", focused: true)
  requireDraft("Unsaved outline")
  press(control("AXButton", "Delete draft"))
  _ = control("AXButton", "Cancel", focused: true)
  press(control("AXButton", "Delete draft"))
  requireDraft("review default")
  _ = control("AXDisclosureTriangle", "Session drafts", focused: true)
  print("cancel preserved edit; confirm restored default and focus")
} else {
  requireDraft("review default")
  checkpoint("ready")
  let topology = control("AXGroup", "Topology worktrees")
  guard
    let main = traverse(
      topology, 0,
      { node, _ in
        text(node, "AXDescription") == "coast main" || text(node, "AXTitle") == "coast main"
      })
  else { fail("missing main node") }
  let start = ProcessInfo.processInfo.systemUptime
  press(main)
  requireDraft("coast default")
  let elapsed = (ProcessInfo.processInfo.systemUptime - start) * 1000
  press(control("AXCheckBox", "review verify"))
  requireDraft("review default")
  press(control("AXPopUpButton", "Settings"))
  let acceleration = control("AXPopUpButton", "Hardware acceleration")
  guard text(acceleration, "AXValue") == CommandLine.arguments[4] else {
    fail("Unexpected acceleration: \(text(acceleration, "AXValue"))")
  }
  print(elapsed, "ms to main; distinct linked and main drafts after restart")
}
