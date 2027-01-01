import AppKit
import ScreenCaptureKit

// Keep only the chosen control's pixels. The capture clock and the key post both use Mach ticks.
final class WindowFrames: NSObject, SCStreamOutput {
  private let condition = NSCondition()
  private var stream: SCStream!
  private var window = CGRect.zero
  private var region = CGRect.zero
  private var samples: [(time: UInt64, pixels: Data)] = []
  private var reference = Data()
  private var seeking = false

  func start(target: NSRunningApplication) {
    guard CGPreflightScreenCaptureAccess() else { fail("Requires existing window capture access") }
    NSApplication.shared.setActivationPolicy(.prohibited)
    let started = DispatchSemaphore(value: 0)
    SCShareableContent.getExcludingDesktopWindows(true, onScreenWindowsOnly: true) {
      content, _ in
      let windows =
        content?.windows.filter {
          $0.windowLayer == 0 && $0.owningApplication?.processID == target.processIdentifier
            && $0.owningApplication?.bundleIdentifier == target.bundleIdentifier
        } ?? []
      guard windows.count == 1, let test = windows.first else { fail("Expected one test window") }
      self.window = test.frame
      let config = SCStreamConfiguration()
      config.width = Int(test.frame.width)
      config.height = Int(test.frame.height)
      config.showsCursor = false
      config.ignoreShadowsSingleWindow = true
      config.minimumFrameInterval = CMTime(value: 1, timescale: 120)
      config.pixelFormat = kCVPixelFormatType_32BGRA
      let stream = SCStream(
        filter: SCContentFilter(desktopIndependentWindow: test), configuration: config,
        delegate: nil)
      self.stream = stream
      do {
        try stream.addStreamOutput(
          self, type: .screen, sampleHandlerQueue: DispatchQueue(label: "frames"))
      } catch { fail("Cannot attach frame observer: \(error)") }
      stream.startCapture { error in
        if let error { fail("Cannot start capture: \(error)") }
        started.signal()
      }
    }
    guard started.wait(timeout: .now() + 5) == .success else { fail("No test window stream") }
  }

  func stop() { stream.stopCapture(completionHandler: nil) }

  func stream(
    _ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType
  ) {
    guard
      let metadata =
        (CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false)
        as? [[SCStreamFrameInfo: Any]])?.first,
      metadata[.status] as? Int == SCFrameStatus.complete.rawValue,
      let time = metadata[.displayTime] as? UInt64, let buffer = sample.imageBuffer
    else { return }
    condition.lock()
    defer { condition.unlock() }
    guard !region.isEmpty else { return }
    guard CVPixelBufferGetWidth(buffer) == Int(window.width),
      CVPixelBufferGetHeight(buffer) == Int(window.height),
      CVPixelBufferLockBaseAddress(buffer, .readOnly) == kCVReturnSuccess
    else { fail("Unexpected test frame") }
    defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
    let base = CVPixelBufferGetBaseAddress(buffer)!.assumingMemoryBound(to: UInt8.self)
    var pixels = Data(capacity: Int(region.width * region.height) * 4)
    for y in Int(region.minY)..<Int(region.maxY) {
      pixels.append(
        base + y * CVPixelBufferGetBytesPerRow(buffer) + Int(region.minX) * 4,
        count: Int(region.width) * 4)
    }
    if samples.count == 3 { samples.removeFirst() }
    samples.append((time, pixels))
    // Freeze the first matching frame even if the waiting thread hasn't resumed yet.
    if seeking && pixels == reference { region = .zero }
    condition.signal()
  }

  func expect(_ element: AXUIElement) {
    var point = CGPoint.zero
    var size = CGSize.zero
    guard let origin = attr(element, "AXPosition"), let extent = attr(element, "AXSize"),
      AXValueGetValue(origin as! AXValue, .cgPoint, &point),
      AXValueGetValue(extent as! AXValue, .cgSize, &size)
    else { fail("Missing control bounds") }
    let rect = CGRect(origin: point, size: size).integral
    guard window.contains(rect), !rect.isEmpty else { fail("Target outside test window: \(rect)") }
    condition.lock()
    defer { condition.unlock() }
    seeking = false
    region = rect.offsetBy(dx: -window.minX, dy: -window.minY)
    samples.removeAll()
    reference = stablePixels()
  }

  private func stablePixels() -> Data {
    let after = mach_absolute_time()
    let deadline = Date().addingTimeInterval(3)
    while condition.wait(until: deadline) {
      let last = samples.suffix(3)
      if last.count == 3, let first = last.first, first.time > after,
        last.allSatisfy({ $0.pixels == first.pixels })
      {
        return first.pixels
      }
    }
    fail("No stable target pixels for \(region)")
  }

  func measure(_ name: String, key: () -> UInt64) -> (ms: Double, gap: Double) {
    condition.lock()
    defer { condition.unlock() }
    guard stablePixels() != reference else { fail("\(name) already visible before key") }
    seeking = true
    let start = key()
    let deadline = Date().addingTimeInterval(3)
    while !region.isEmpty {
      if !condition.wait(until: deadline) { fail("No \(name) reference match") }
    }
    let t = samples[2].time
    let previous = samples[1].time
    guard t > start, t > previous else { fail("Stale \(name) frame") }
    var scale = mach_timebase_info_data_t()
    mach_timebase_info(&scale)
    let ms = Double(scale.numer) / Double(scale.denom) / 1e6
    return (Double(t - start) * ms, Double(t - previous) * ms)
  }
}
