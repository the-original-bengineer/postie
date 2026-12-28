// Turns speech into text on this Mac, with the model Parakeet, and tells voices apart. Nothing that is said leaves the Mac. The first start fetches the models, once.
//
// listen hear     Standard input has pieces of speech, one after the other: a number, how many samples there are, both with four bytes, and the samples at 16 kHz as floats. For each one a line of JSON goes to
//                 standard output, in the same order: {"id": 1, "words": ["And", "150", "copies."], "times": [0.1, 0.5, 1.2]}. It ends when the input does.
// listen voices   Behind it stands a WAV file with two channels at 16 kHz. Who speaks when on the right one goes to standard output: {"from": 1.2, "till": 4.5, "voice": 2}.
//
// Before the first of these come lines such as {"loading": 0.4}, and {"ready": true} when it can begin. What goes wrong is {"wrong": "..."}, and then it ends with 1.
import FluidAudio
import Foundation

let rate = 16_000
/// The model wants more than a short word.
let least = rate * 3 / 2

func say(_ line: [String: Any]) {
    guard var data = try? JSONSerialization.data(withJSONObject: line) else { return }
    data.append(10)
    try? FileHandle.standardOutput.write(contentsOf: data)
}

func stop(_ why: String) -> Never {
    say(["wrong": why])
    exit(1)
}

/// So many bytes, or nothing when there are no more.
func read(_ count: Int) -> Data? {
    var all = Data()
    while all.count < count {
        guard let more = try? FileHandle.standardInput.read(upToCount: count - all.count), !more.isEmpty else { return nil }
        all.append(more)
    }
    return all
}

func number(_ data: Data, at: Int) -> Int {
    data.withUnsafeBytes { Int(UInt32(littleEndian: $0.loadUnaligned(fromByteOffset: at, as: UInt32.self))) }
}

/// The words, each with the second in which it begins. A model for speech writes parts of words, and a new word begins with a space.
func words(of result: ASRResult) -> (words: [String], times: [Double]) {
    var (words, times): ([String], [Double]) = ([], [])
    for part in result.tokenTimings ?? [] {
        let text = part.token.replacingOccurrences(of: "\u{2581}", with: " ")
        let own = text.trimmingCharacters(in: .whitespaces)
        if own.isEmpty { continue }
        if words.isEmpty || text.hasPrefix(" ") {
            words.append(own)
            times.append(part.startTime)
        } else {
            words[words.count - 1] += own
        }
    }
    let whole = result.text.split(whereSeparator: \.isWhitespace).map(String.init)
    // The text is what counts. Where its words are others, their times are not known.
    return whole.count == words.count ? (whole, times) : (whole, [])
}

func hear() async throws {
    let models = try await AsrModels.downloadAndLoad(version: .ultra) { say(["loading": $0.fractionCompleted]) }
    let manager = AsrManager(config: .default)
    try await manager.loadModels(models)
    let layers = await manager.decoderLayerCount
    say(["ready": true])
    while let head = read(8) {
        let (id, count) = (number(head, at: 0), number(head, at: 4))
        guard count <= rate * 60, let data = read(count * 4) else { break }
        var sound = [Float](repeating: 0, count: max(count, least))
        data.withUnsafeBytes { bytes in for n in 0..<count { sound[n] = Float(bitPattern: UInt32(littleEndian: bytes.loadUnaligned(fromByteOffset: n * 4, as: UInt32.self))) } }
        do {
            // Each piece stands for itself, because the two sides of a call come in turns.
            var state = try TdtDecoderState(decoderLayers: layers)
            let found = words(of: try await manager.transcribe(sound, decoderState: &state))
            say(["id": id, "words": found.words, "times": found.times])
        } catch {
            say(["id": id, "words": [String](), "times": [Double]()])
        }
    }
}

func voices(_ path: String) async throws {
    let data = try Data(contentsOf: URL(fileURLWithPath: path), options: .mappedIfSafe)
    guard data.count > 44 + 4 * rate else { return say(["ready": true]) }
    let count = (data.count - 44) / 4
    var sound = [Float](repeating: 0, count: count)
    data.withUnsafeBytes { bytes in for n in 0..<count { sound[n] = Float(Int16(littleEndian: bytes.loadUnaligned(fromByteOffset: 46 + n * 4, as: Int16.self))) / 32_768 } }
    let manager = OfflineDiarizerManager(config: .default)
    try await manager.prepareModels()
    say(["ready": true])
    let found = try await manager.process(audio: sound)
    var known: [String] = []
    for turn in found.segments {
        if !known.contains(turn.speakerId) { known.append(turn.speakerId) }
        say(["from": Double(turn.startTimeSeconds), "till": Double(turn.endTimeSeconds), "voice": (known.firstIndex(of: turn.speakerId) ?? 0) + 1])
    }
}

let given = CommandLine.arguments
do {
    switch given.dropFirst().first {
    case "hear": try await hear()
    case "voices" where given.count > 2: try await voices(given[2])
    default: stop("Say what to do: hear or voices.")
    }
} catch {
    stop(error.localizedDescription)
}
