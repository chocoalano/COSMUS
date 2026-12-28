// Jembatan ke pengenal dan pembaca suara milik macOS. Aturannya di docs/06-security.md bagian "Suara".
//
// Berkas ini tidak boleh menulis suara ke disk, membuka jaringan, atau memakai pengenal yang bisa mengirim suara ke
// server. `scripts/check.sh policy` memeriksanya.

import AVFoundation
import Speech
import os

/// Urutannya sama dengan `Hearing` di `lib.rs`.
private enum State: Int32 {
  case unsupported = 0
  case denied
  case unprepared
  case ready
}

/// Urutannya sama dengan yang dibaca `macos.rs`. `ended` dikirim tepat satu kali, sebagai yang terakhir.
enum Kind: Int32 {
  case ended = 0
  case settled
  case tentative
  case failed
}

public typealias Report = @convention(c) (UnsafeMutableRawPointer, Int32, UnsafePointer<UInt8>?, Int) -> Void

/// Sisi Rust yang menerima kabarnya, satu per satu. Rust melepas konteksnya begitu menerima `ended`, jadi yang datang
/// sesudahnya dibuang di sini.
final class Listener: @unchecked Sendable {
  private let context: UnsafeMutableRawPointer
  private let report: Report
  private let isOpen = OSAllocatedUnfairLock(initialState: true)

  init(context: UnsafeMutableRawPointer, report: @escaping Report) { (self.context, self.report) = (context, report) }

  func tell(_ kind: Kind, _ text: String = "") {
    var text = text
    text.withUTF8 { bytes in
      isOpen.withLockUnchecked { isOpen in
        guard isOpen else { return }
        isOpen = kind != .ended
        report(context, kind.rawValue, bytes.baseAddress, bytes.count)
      }
    }
  }
}

private let language = Locale(identifier: "id-ID")

/// Menjalankan pekerjaan async dan menunggunya. Hanya dipanggil dari thread Rust yang boleh menunggu.
func waiting<T: Sendable>(_ work: @escaping @Sendable () async -> T) -> T {
  let gate = DispatchSemaphore(value: 0)
  let answer = OSAllocatedUnfairLock<T?>(initialState: nil)
  Task.detached {
    let found = await work()
    answer.withLock { $0 = found }
    gate.signal()
  }
  gate.wait()
  return answer.withLock { $0! }
}

// MARK: - Mendengar

@available(macOS 26, *)
private func transcriber() async -> DictationTranscriber? {
  guard let locale = await DictationTranscriber.supportedLocale(equivalentTo: language) else { return nil }
  return transcriber(for: locale)
}

@available(macOS 26, *)
private func transcriber(for locale: Locale) -> DictationTranscriber {
  DictationTranscriber(
    locale: locale, contentHints: [], transcriptionOptions: [.punctuation], reportingOptions: [.volatileResults],
    attributeOptions: [])
}

/// Keadaan paket bahasa ini. macOS menyebutnya belum terpasang sampai aplikasinya sendiri memesannya, juga bila paketnya
/// sudah ada di Mac ini. Memesan yang sudah ada tidak mengunduh apa pun.
@available(macOS 26, *)
func assets(for locale: Locale) async -> AssetInventory.Status {
  let module = transcriber(for: locale)
  let status = await AssetInventory.status(forModules: [module])
  let wanted = locale.identifier(.bcp47)
  guard status == .supported,
    await DictationTranscriber.installedLocales.contains(where: { $0.identifier(.bcp47) == wanted }),
    (try? await AssetInventory.reserve(locale: locale)) != nil
  else { return status }
  return await AssetInventory.status(forModules: [module])
}

/// Tanpa penjelasan izin di bundelnya, macOS menghentikan aplikasi yang meminta mikrofon.
private var explainsMicrophone: Bool {
  Bundle.main.object(forInfoDictionaryKey: "NSMicrophoneUsageDescription") != nil
}

@available(macOS 26, *)
private func state() async -> State {
  guard explainsMicrophone, let locale = await DictationTranscriber.supportedLocale(equivalentTo: language)
  else { return .unsupported }
  let assets = await assets(for: locale)
  if assets == .unsupported { return .unsupported }
  switch AVCaptureDevice.authorizationStatus(for: .audio) {
  case .denied, .restricted: return .denied
  case .authorized: return assets == .installed ? .ready : .unprepared
  default: return .unprepared
  }
}

@_cdecl("cosmus_voice_state")
public func voiceState() -> Int32 {
  guard #available(macOS 26, *) else { return State.unsupported.rawValue }
  return waiting { await state() }.rawValue
}

/// Meminta izin mikrofon, lalu meminta macOS mengambil paket bahasanya. Bisa memakan waktu beberapa menit.
@_cdecl("cosmus_voice_prepare")
public func voicePrepare() -> Int32 {
  guard #available(macOS 26, *) else { return State.unsupported.rawValue }
  return waiting {
    guard explainsMicrophone, let module = await transcriber() else { return State.unsupported }
    guard await AVCaptureDevice.requestAccess(for: .audio) else { return State.denied }
    if let request = try? await AssetInventory.assetInstallationRequest(supporting: [module]) {
      try? await request.downloadAndInstall()
    }
    return await state()
  }.rawValue
}

/// Asal suaranya: mikrofon, atau berkas di tes.
protocol Source: Sendable {
  var format: AVAudioFormat { get }
  /// `gives` menerima potongan yang hanya boleh dibaca selama panggilannya. `ends` berarti sumbernya habis atau berubah.
  func start(gives: @escaping @Sendable (AVAudioPCMBuffer) -> Void, ends: @escaping @Sendable () -> Void) throws
  func stop()
}

struct Unusable: Error {}

private final class Microphone: Source, @unchecked Sendable {
  /// Sesudah sebanyak ini, perubahannya dianggap mikrofon yang bermasalah.
  private static let mostChanges = 5
  private let engine = AVAudioEngine()
  /// Semua yang di bawah ini hanya disentuh di antrean ini.
  private let queue = DispatchQueue(label: "id.cosmus.mikrofon")
  private var watcher: (any NSObjectProtocol)?
  private var (isClosed, changes) = (false, 0)

  var format: AVAudioFormat { engine.inputNode.outputFormat(forBus: 0) }

  func start(gives: @escaping @Sendable (AVAudioPCMBuffer) -> Void, ends: @escaping @Sendable () -> Void) throws {
    try queue.sync {
      // Headset yang baru dipakai atau dilepas mengubah bentuk suaranya, dan macOS menghentikan mesinnya.
      watcher = NotificationCenter.default.addObserver(
        forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil
      ) { [weak self] _ in
        guard let self else { return }
        queue.async { self.reopen(gives, ends) }
      }
      try open(gives)
    }
  }

  private func open(_ gives: @escaping @Sendable (AVAudioPCMBuffer) -> Void) throws {
    // Tanpa mikrofon, kecepatannya nol dan `installTap` menghentikan aplikasinya.
    let format = format
    guard format.sampleRate > 0, format.channelCount > 0 else { throw Unusable() }
    engine.inputNode.removeTap(onBus: 0)
    engine.inputNode.installTap(onBus: 0, bufferSize: 4_096, format: format) { buffer, _ in gives(buffer) }
    engine.prepare()
    try engine.start()
  }

  private func reopen(_ gives: @escaping @Sendable (AVAudioPCMBuffer) -> Void, _ ends: @Sendable () -> Void) {
    guard !isClosed else { return }
    changes += 1
    if changes > Self.mostChanges || (try? open(gives)) == nil { ends() }
  }

  func stop() {
    queue.sync {
      isClosed = true
      if let watcher { NotificationCenter.default.removeObserver(watcher) }
      watcher = nil
      engine.inputNode.removeTap(onBus: 0)
      engine.stop()
    }
  }
}

/// Mengubah potongan suara ke bentuk yang diminta pengenalnya. Selalu menyalin, karena potongan aslinya dipakai ulang.
private final class Copier: @unchecked Sendable {
  private let format: AVAudioFormat
  private let converter = OSAllocatedUnfairLock<AVAudioConverter?>(uncheckedState: nil)

  init(to format: AVAudioFormat) { self.format = format }

  func copy(_ buffer: AVAudioPCMBuffer) -> AVAudioPCMBuffer? {
    converter.withLockUnchecked { known in
      if known?.inputFormat != buffer.format {
        known = AVAudioConverter(from: buffer.format, to: format)
        known?.primeMethod = .none
      }
      let ratio = format.sampleRate / buffer.format.sampleRate
      let frames = AVAudioFrameCount((Double(buffer.frameLength) * ratio).rounded(.up)) + 1
      guard let known, let copy = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames) else { return nil }
      nonisolated(unsafe) let given = buffer
      nonisolated(unsafe) var isGiven = false
      let status = known.convert(to: copy, error: nil) { _, status in
        status.pointee = isGiven ? .noDataNow : .haveData
        defer { isGiven = true }
        return isGiven ? nil : given
      }
      return status == .error || copy.frameLength == 0 ? nil : copy
    }
  }
}

/// Yang sedang didengarkan. Hanya satu, dan mengakhirinya berarti menutup aliran ini.
private let listening = OSAllocatedUnfairLock<AsyncStream<Void>.Continuation?>(initialState: nil)

@available(macOS 26, *)
private func hear(_ source: any Source, _ stops: AsyncStream<Void>, _ stopper: AsyncStream<Void>.Continuation, _ listener: Listener) async {
  let (inputs, input) = AsyncStream<AnalyzerInput>.makeStream()
  var closing: (() async -> Void)?
  var reading: Task<Void, any Error>?
  do {
    guard let module = await transcriber(),
      let format = await SpeechAnalyzer.bestAvailableAudioFormat(
        compatibleWith: [module], considering: source.format)
    else { throw Unusable() }
    let copier = Copier(to: format)
    let analyzer = SpeechAnalyzer(modules: [module])
    closing = { await analyzer.cancelAndFinishNow() }
    let results = Task {
      for try await result in module.results {
        listener.tell(result.isFinal ? .settled : .tentative, String(result.text.characters))
      }
    }
    reading = results
    try await analyzer.prepareToAnalyze(in: format)
    try await analyzer.start(inputSequence: inputs)
    try source.start(
      gives: { if let copy = copier.copy($0) { input.yield(AnalyzerInput(buffer: copy)) } },
      ends: { stopper.finish() })
    for await _ in stops {}
    source.stop()
    input.finish()
    // Kata terakhir baru keluar sesudah suaranya habis dibaca.
    try await analyzer.finalizeAndFinishThroughEndOfInput()
    try await results.value
  } catch {
    source.stop()
    input.finish()
    await closing?()
    reading?.cancel()
    listener.tell(.failed)
  }
}

/// `false` bila masih ada yang didengarkan. Selain itu `listener` pasti menerima `ended`.
@available(macOS 26, *)
func listen(to source: any Source, _ listener: Listener) -> Bool {
  let (stops, stopper) = AsyncStream<Void>.makeStream()
  let isFree = listening.withLock { current in
    guard current == nil else { return false }
    current = stopper
    return true
  }
  guard isFree else { return false }
  Task.detached {
    await hear(source, stops, stopper, listener)
    listening.withLock { $0 = nil }
    listener.tell(.ended)
  }
  return true
}

@_cdecl("cosmus_voice_listen")
public func voiceListen(_ context: UnsafeMutableRawPointer, _ report: @escaping Report) -> Bool {
  guard #available(macOS 26, *), explainsMicrophone,
    AVCaptureDevice.authorizationStatus(for: .audio) == .authorized
  else { return false }
  return listen(to: Microphone(), Listener(context: context, report: report))
}

/// Mikrofonnya berhenti, lalu yang sudah terucap diselesaikan.
@_cdecl("cosmus_voice_stop")
public func voiceStop() {
  listening.withLock { $0 }?.finish()
}

// MARK: - Membacakan

func indonesianVoice() -> AVSpeechSynthesisVoice? { AVSpeechSynthesisVoice(language: "id-ID") }

/// Satu pembacaan. Dibuat, dipakai, dan dilepas di thread utama.
@MainActor
private final class Reading: NSObject, AVSpeechSynthesizerDelegate {
  static var current: Reading?
  private let synthesizer = AVSpeechSynthesizer()
  private var listener: Listener?

  init(_ listener: Listener) {
    self.listener = listener
    super.init()
    synthesizer.delegate = self
  }

  func start(_ text: String) {
    let utterance = AVSpeechUtterance(string: text)
    utterance.voice = indonesianVoice()
    synthesizer.speak(utterance)
  }

  func end() {
    synthesizer.stopSpeaking(at: .immediate)
    let told = listener
    listener = nil
    if Reading.current === self { Reading.current = nil }
    told?.tell(.ended)
  }

  nonisolated func speechSynthesizer(_: AVSpeechSynthesizer, didFinish _: AVSpeechUtterance) {
    DispatchQueue.main.async { self.end() }
  }

  nonisolated func speechSynthesizer(_: AVSpeechSynthesizer, didCancel _: AVSpeechUtterance) {
    DispatchQueue.main.async { self.end() }
  }
}

@_cdecl("cosmus_voice_can_read")
public func voiceCanRead() -> Bool { indonesianVoice() != nil }

/// `false` bila tidak ada suara bahasa Indonesia. Selain itu `ended` pasti dikirim, juga saat dihentikan.
@_cdecl("cosmus_voice_read")
public func voiceRead(
  _ text: UnsafePointer<UInt8>, _ count: Int, _ context: UnsafeMutableRawPointer, _ report: @escaping Report
) -> Bool {
  guard indonesianVoice() != nil else { return false }
  let text = String(decoding: UnsafeBufferPointer(start: text, count: count), as: UTF8.self)
  let listener = Listener(context: context, report: report)
  DispatchQueue.main.async {
    Reading.current?.end()
    let reading = Reading(listener)
    Reading.current = reading
    reading.start(text)
  }
  return true
}

@_cdecl("cosmus_voice_hush")
public func voiceHush() {
  DispatchQueue.main.async { Reading.current?.end() }
}
