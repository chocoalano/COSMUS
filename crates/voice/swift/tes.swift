// Hanya untuk tes: suara dari berkas lewat jalur yang sama dengan mikrofon, dan pembacaan tanpa bunyi.

import AVFoundation
import Speech
import os

private final class Recording: Source, @unchecked Sendable {
  private let file: AVAudioFile

  init(_ path: String) throws { file = try AVAudioFile(forReading: URL(fileURLWithPath: path)) }

  var format: AVAudioFormat { file.processingFormat }

  func start(gives: @escaping @Sendable (AVAudioPCMBuffer) -> Void, ends: @escaping @Sendable () -> Void) throws {
    guard let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 4_096) else { throw Unusable() }
    while file.framePosition < file.length {
      try file.read(into: buffer)
      gives(buffer)
    }
    ends()
  }

  func stop() {}
}

private func path(_ text: UnsafePointer<UInt8>, _ count: Int) -> String {
  String(decoding: UnsafeBufferPointer(start: text, count: count), as: UTF8.self)
}

/// Keadaan paket bahasanya saja, tanpa izin mikrofon: 0 tidak didukung, 1 belum terpasang, 2 terpasang.
@_cdecl("cosmus_voice_test_language")
public func testLanguage() -> Int32 {
  guard #available(macOS 26, *) else { return 0 }
  return waiting {
    guard let locale = await DictationTranscriber.supportedLocale(equivalentTo: Locale(identifier: "id-ID"))
    else { return 0 }
    let module = DictationTranscriber(locale: locale, preset: .progressiveLongDictation)
    switch await AssetInventory.status(forModules: [module]) {
    case .installed: return 2
    case .unsupported: return 0
    default: return 1
    }
  }
}

@_cdecl("cosmus_voice_test_install")
public func testInstall() -> Bool {
  guard #available(macOS 26, *) else { return false }
  return waiting {
    let module = DictationTranscriber(locale: Locale(identifier: "id-ID"), preset: .progressiveLongDictation)
    guard let request = try? await AssetInventory.assetInstallationRequest(supporting: [module]) else { return true }
    return (try? await request.downloadAndInstall()) != nil
  }
}

@_cdecl("cosmus_voice_test_hear")
public func testHear(
  _ name: UnsafePointer<UInt8>, _ count: Int, _ context: UnsafeMutableRawPointer, _ report: @escaping Report
) -> Bool {
  guard #available(macOS 26, *), let source = try? Recording(path(name, count)) else { return false }
  return listen(to: source, Listener(context: context, report: report))
}

/// Membuat suaranya tanpa membunyikannya, ke berkas. Mengembalikan jumlah potongan suaranya.
@_cdecl("cosmus_voice_test_render")
public func testRender(
  _ text: UnsafePointer<UInt8>, _ count: Int, _ name: UnsafePointer<UInt8>, _ nameCount: Int
) -> Int {
  let (said, target) = (path(text, count), URL(fileURLWithPath: path(name, nameCount)))
  let (done, frames) = (DispatchSemaphore(value: 0), OSAllocatedUnfairLock(initialState: 0))
  let synthesizer = AVSpeechSynthesizer()
  let utterance = AVSpeechUtterance(string: said)
  utterance.voice = indonesianVoice()
  nonisolated(unsafe) var file: AVAudioFile?
  synthesizer.write(utterance) { buffer in
    guard let buffer = buffer as? AVAudioPCMBuffer, buffer.frameLength > 0 else {
      done.signal()
      return
    }
    if file == nil {
      file = try? AVAudioFile(
        forWriting: target, settings: buffer.format.settings, commonFormat: buffer.format.commonFormat,
        interleaved: buffer.format.isInterleaved)
    }
    try? file?.write(from: buffer)
    let count = Int(buffer.frameLength)
    frames.withLock { $0 += count }
  }
  // Potongan suaranya dikirim lewat antrean utama, yang di aplikasi selalu berjalan.
  let limit = Date(timeIntervalSinceNow: 30)
  while done.wait(timeout: .now()) == .timedOut, Date() < limit {
    RunLoop.current.run(mode: .default, before: Date(timeIntervalSinceNow: 0.05))
  }
  file = nil
  return frames.withLock { $0 }
}

/// Bahasa yang sudah terpasang di Mac ini, tetapi belum dipesan program ini, dianggap siap: 0 tidak ada bahasa seperti
/// itu, 1 tetap dianggap belum terpasang, 2 siap. Pesanannya dilepas lagi.
@_cdecl("cosmus_voice_test_reserved")
public func testReserved() -> Int32 {
  guard #available(macOS 26, *) else { return 0 }
  return waiting {
    guard let locale = await DictationTranscriber.installedLocales.first else { return 0 }
    for reserved in await AssetInventory.reservedLocales { await AssetInventory.release(reservedLocale: reserved) }
    let found = await assets(for: locale)
    for reserved in await AssetInventory.reservedLocales { await AssetInventory.release(reservedLocale: reserved) }
    return found == .installed ? 2 : 1
  }
}
