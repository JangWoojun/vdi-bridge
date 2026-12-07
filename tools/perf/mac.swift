// swiftc mac.swift -o /tmp/vdibridge-perf-mac
import AppKit
import ApplicationServices
import CryptoKit

let args = Array(CommandLine.arguments.dropFirst())
func attribute(_ node: AXUIElement, _ name: String) -> AnyObject? {
  var value: CFTypeRef?
  AXUIElementCopyAttributeValue(node, name as CFString, &value)
  return value
}
func find(_ node: AXUIElement, _ label: String, _ depth: Int = 0) -> AXUIElement? {
  if depth > 22 { return nil }
  let values = ["AXTitle", "AXDescription", "AXValue"].compactMap { attribute(node, $0) as? String }
  if values.contains(label)
    || (label == "RESULT " && values.contains(where: { $0.hasPrefix(label) }))
  {
    return node
  }
  for child in attribute(node, "AXChildren") as? [AXUIElement] ?? [] {
    if let hit = find(child, label, depth + 1) { return hit }
  }
  return nil
}
if args[0] == "key" {
  // A fresh synthetic test identity; only its public key leaves this helper.
  let key = Curve25519.Signing.PrivateKey()
  let seed = key.rawRepresentation
  let pub = key.publicKey.rawRepresentation
  let der =
    Data([0x30, 0x51, 2, 1, 1, 0x30, 5, 6, 3, 0x2b, 0x65, 0x70, 4, 0x22, 4, 0x20]) + seed
    + Data([0x81, 0x21, 0]) + pub
  let path = URL(fileURLWithPath: args[1])
  try der.write(to: path, options: .withoutOverwriting)
  try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: path.path)
  print(pub.map { String(format: "%02x", $0) }.joined())
} else if args[0] == "launch" {
  var pid: pid_t = 0
  let start = ProcessInfo.processInfo.systemUptime
  let config = NSWorkspace.OpenConfiguration()
  if args.count == 3 { config.environment = ["HOME": args[2], "CFFIXED_USER_HOME": args[2]] }
  config.createsNewApplicationInstance = true
  NSWorkspace.shared.openApplication(at: URL(fileURLWithPath: args[1]), configuration: config) {
    app, error in
    guard let app = app else {
      fputs("\(String(describing:error))\n", stderr)
      exit(1)
    }
    pid = app.processIdentifier
  }
  var visible: Double?
  var pressed = false
  var lastActivation = 0.0
  var lastPress = 0.0
  while ProcessInfo.processInfo.systemUptime - start < 60 {
    RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.012))
    if pid == 0 { continue }
    let now = ProcessInfo.processInfo.systemUptime
    if now - lastActivation >= 1, let app = NSRunningApplication(processIdentifier: pid),
      !app.isActive
    {
      _ = app.activate(options: [.activateAllWindows])
      lastActivation = now
    }
    if visible == nil {
      let list =
        CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        as? [[String: Any]]
      if list?.contains(where: {
        $0[kCGWindowOwnerPID as String] as? Int32 == pid
          && $0[kCGWindowLayer as String] as? Int == 0
      }) == true {
        visible = ProcessInfo.processInfo.systemUptime - start
      }
    }
    guard let visible = visible else { continue }
    let ax = AXUIElementCreateApplication(pid)
    guard let windows = attribute(ax, "AXWindows") as? [AXUIElement], let window = windows.first
    else { continue }
    if pressed, find(window, "패키지 가져오기") != nil {
      print("\(pid) \(visible*1000) \((ProcessInfo.processInfo.systemUptime-start)*1000)")
      exit(0)
    }
    if now - lastPress >= 0.5, let button = find(window, "받은 항목"),
      attribute(button, "AXEnabled") as? Bool == true
    {
      lastPress = now
      if AXUIElementPerformAction(button, kAXPressAction as CFString) == .success { pressed = true }
    }
  }
  fputs(
    "Launch observation timed out: pid=\(pid) visible=\(visible != nil) pressed=\(pressed) AX=\(AXIsProcessTrusted())\n",
    stderr)
  if pid != 0 { kill(pid, SIGTERM) }
  exit(3)
} else {
  let pid = Int32(args[1])!
  let ax = AXUIElementCreateApplication(pid)
  // A covered WebView may suspend animation frames during the paint measurement.
  if let app = NSRunningApplication(processIdentifier: pid), !app.isActive {
    _ = app.activate(options: [.activateAllWindows])
  }
  guard let windows = attribute(ax, "AXWindows") as? [AXUIElement], let window = windows.first,
    let node = find(window, args[2])
  else { exit(2) }
  if args[0] == "press" {
    exit(AXUIElementPerformAction(node, kAXPressAction as CFString) == .success ? 0 : 1)
  }
  for field in ["AXValue", "AXTitle", "AXDescription"] {
    if let s = attribute(node, field) as? String, s.hasPrefix(args[2]) {
      print(s)
      exit(0)
    }
  }
  exit(2)
}
