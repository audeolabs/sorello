import Accelerate
import Foundation

/// A tap GRU: the "LFTP" version 1 file of localflow-swipe `tap/export_ios.py` (ARCHITECTURE.md, "Soft
/// key edges"). Little-endian:
///
///     "LFTP"  u32 version (1)  u32 embed  u32 hidden  u32 context_length  u32 inputs (33)  u32 outputs (31)
///     f32 temperature
///     f32 arrays, row-major: embedding [inputs][embed] (row 0, padding, unused), w_ih [3 hidden][embed],
///     w_hh [3 hidden][hidden], b_ih [3 hidden], b_hh [3 hidden], w_out [outputs][hidden], b_out [outputs]
///
/// Gates are PyTorch's, in r, z, n order: r = σ(W_ir x + b_ir + W_hr h + b_hr), z likewise,
/// n = tanh(W_in x + b_in + r ⊙ (W_hn h + b_hn)), h' = (1 − z) ⊙ n + z ⊙ h, from h = 0. Inputs are symbol
/// ids 1...31 (`TapPrior.symbols`) and BOS (32); output j is the logit of symbol id j + 1. Float32 as in
/// the reference. Read in place from its file, which `load` maps: only the input projections are computed into memory
/// (50 KB for the bundled model). Immutable after loading, so it is shared unchecked.
final class TapModel: @unchecked Sendable {
    enum FormatError: LFBinaryFileError, Equatable {
        case badMagic
        case unsupportedVersion
        /// Inputs or outputs other than 33 and 31, or sizes out of range.
        case unsupportedShape
        /// The data's length disagrees with the header's sizes.
        case wrongSize
        /// A weight or the temperature is not finite (or the temperature not positive).
        case invalidValues
    }

    static let version: UInt32 = 1
    static let inputs = 33
    static let outputs = 31
    static let bos = 32
    /// Accepted sizes; the bundled models are far smaller.
    static let sizeRange = 1 ... 4_096

    let embed: Int
    let hidden: Int
    /// A context at least this long is read as its last `contextLength` symbols from a zero state.
    let contextLength: Int
    let temperature: Float

    /// W_ih · E[id] + b_ih for every input id, [inputs][3 hidden]: the only weights copied out of the file.
    private let inputProjections: [Float]
    /// The file, 8-aligned (mapped by `load`): w_hh, b_hh and the read-out rows of the OUTPUT symbols (ids 1...27, a–z
    /// and space) are read in place from it, at these byte offsets.
    private let data: Data
    private let wHH: Int
    private let bHH: Int
    private let wOut: Int
    private let bOut: Int

    init(data input: Data) throws {
        try LFBinaryFile.checkHeader(input, magic: "LFTP", version: Self.version, header: 32, as: FormatError.self)
        let data = LFBinaryFile.aligned(input)
        // embed, hidden, context_length, inputs, outputs.
        let header: [Int] = data.withUnsafeBytes { raw in (2 ..< 7).map { Int(LFBinaryFile.u32(raw, 4 * $0)) } }
        let embed = header[0], hidden = header[1], contextLength = header[2]
        guard header[3] == Self.inputs, header[4] == Self.outputs, Self.sizeRange.contains(embed),
              Self.sizeRange.contains(hidden), Self.sizeRange.contains(contextLength) else {
            throw FormatError.unsupportedShape
        }
        let gates = 3 * hidden
        let sizes = [Self.inputs * embed, gates * embed, gates * hidden, gates, gates, Self.outputs * hidden, Self.outputs]
        guard data.count == 32 + 4 * sizes.reduce(0, +) else { throw FormatError.wrongSize }
        // The temperature at 28, then the arrays, each at its byte offset.
        var starts: [Int] = []
        var at = 32
        for size in sizes {
            starts.append(at)
            at += 4 * size
        }
        let (temperature, finite) = data.withUnsafeBytes { raw in
            (LFBinaryFile.f32(raw, 28), stride(from: 28, to: raw.count, by: 4).allSatisfy { LFBinaryFile.f32(raw, $0).isFinite })
        }
        guard finite, temperature > 0 else { throw FormatError.invalidValues }
        var projections = [Float](repeating: 0, count: Self.inputs * gates)
        data.withUnsafeBytes { raw in
            func weight(_ section: Int, _ index: Int) -> Float { LFBinaryFile.f32(raw, starts[section] + 4 * index) }
            for id in 0 ..< Self.inputs {
                for row in 0 ..< gates {
                    var sum: Float = 0
                    for column in 0 ..< embed { sum += weight(1, row * embed + column) * weight(0, id * embed + column) }
                    projections[id * gates + row] = sum + weight(3, row)
                }
            }
        }
        self.embed = embed
        self.hidden = hidden
        self.contextLength = contextLength
        self.temperature = temperature
        inputProjections = projections
        self.data = data
        wHH = starts[2]
        bHH = starts[4]
        wOut = starts[5]
        bOut = starts[6]
    }

    /// Maps a model file. Call off the main thread.
    static func load(from url: URL) throws -> TapModel {
        try TapModel(data: Data(contentsOf: url, options: .alwaysMapped))
    }

    /// A zero state.
    var initialState: [Float] { [Float](repeating: 0, count: hidden) }

    /// One GRU step on input id `symbol` (1...32), in place. `scratch` holds W_hh · h.
    func step(_ state: inout [Float], symbol: Int, scratch: inout [Float]) {
        let h = hidden
        data.withUnsafeBytes { raw in
            let wHH = raw.baseAddress!.advanced(by: self.wHH).assumingMemoryBound(to: Float.self)
            let bHH = raw.baseAddress!.advanced(by: self.bHH).assumingMemoryBound(to: Float.self)
            state.withUnsafeBufferPointer { hPointer in
                scratch.withUnsafeMutableBufferPointer { out in
                    vDSP_mmul(wHH, 1, hPointer.baseAddress!, 1, out.baseAddress!, 1, vDSP_Length(3 * h), 1, vDSP_Length(h))
                }
            }
            let x = symbol * 3 * h
            for i in 0 ..< h {
                let r = Self.sigmoid(inputProjections[x + i] + (scratch[i] + bHH[i]))
                let z = Self.sigmoid(inputProjections[x + h + i] + (scratch[h + i] + bHH[h + i]))
                let n = tanh(inputProjections[x + 2 * h + i] + r * (scratch[2 * h + i] + bHH[2 * h + i]))
                state[i] = (1 - z) * n + z * state[i]
            }
        }
    }

    /// log_softmax(logits / temperature) over the OUTPUT symbols, from a state.
    func logProbs(_ state: [Float]) -> [Double] {
        let count = TapPrior.output.count
        var logits = [Float](repeating: 0, count: count)
        let scaled: [Double] = data.withUnsafeBytes { raw in
            let wOut = raw.baseAddress!.advanced(by: self.wOut).assumingMemoryBound(to: Float.self)
            let bOut = raw.baseAddress!.advanced(by: self.bOut).assumingMemoryBound(to: Float.self)
            state.withUnsafeBufferPointer { hPointer in
                logits.withUnsafeMutableBufferPointer { out in
                    vDSP_mmul(wOut, 1, hPointer.baseAddress!, 1, out.baseAddress!, 1, vDSP_Length(count), 1, vDSP_Length(hidden))
                }
            }
            return (0 ..< count).map { Double((logits[$0] + bOut[$0]) / temperature) }
        }
        let top = scaled.max() ?? 0
        let logSum = top + log(scaled.reduce(0) { $0 + exp($1 - top) })
        return scaled.map { $0 - logSum }
    }

    private static func sigmoid(_ x: Float) -> Float { 1 / (1 + exp(-x)) }
}

/// The tap prior (ARCHITECTURE.md, "Soft key edges"): from the text before the cursor, the log
/// probabilities of the next letter or space, and the recent surprise. Reference: localflow-swipe
/// `tap/neural.py`, `tap/alphabet.py` and `keyboard_prior` in `tap/export_ios.py`.
///
/// - A normalized context shorter than the model's `contextLength` is read as BOS then the context, so
///   one run gives every prefix's output; a longer one as its last `contextLength` symbols from a zero
///   state.
/// - Log probabilities (and, for BOS runs, the state) are cached in memory by normalized prefix, at
///   most `cacheLimit` entries, least recently used out first: a typical tap costs one GRU step. Results
///   are the same as from a cold cache.
/// - Main thread only. The context, its normalized form, the cache and the predictions stay in memory;
///   `clear()` drops them. Nothing here logs, stores or sends them.
/// - `Reading.rolling` (the keyboard's) reads a context at least `contextLength` long differently, so that typing
///   on past that length stays about one GRU step a tap (`Reading`).
struct TapPrior {
    /// The context alphabet: ids 1...31 in this order; BOS is 32.
    static let symbols = Array("abcdefghijklmnopqrstuvwxyz '0.#".unicodeScalars)
    /// The prior's columns: a–z and space.
    static let output = Array("abcdefghijklmnopqrstuvwxyz ".unicodeScalars)
    static let cacheLimit = 16

    /// How a normalized context at least the model's `contextLength` (n) long is read. Shorter ones are always read
    /// from BOS.
    enum Reading: Equatable, Sendable {
        /// Its last n symbols from a zero state (the reference's `keyboard_prior`): every new character is a new
        /// window, n GRU steps from scratch.
        case windowed
        /// From a zero state at the last multiple of h = n / 2 (at least 1) that leaves at least h symbols, so its last
        /// h to 2h − 1 symbols: a run each character continues, about one GRU step a tap, and h steps once every h
        /// characters, when the run moves on. Within the length the model was trained on, as a window is.
        case rolling
    }

    let model: TapModel
    /// How many of the context's last letters and spaces the recent surprise averages.
    let surpriseWindow: Int
    let reading: Reading

    private struct Entry {
        var logProbs: [Double]
        /// The state after the prefix, for BOS and rolling runs (to continue from); nil for windows.
        var state: [Float]?
        var used: Int
    }

    private var cache: [String: Entry] = [:]
    private var clock = 0
    private var scratch: [Float]
    /// GRU steps run since this prior was made: what a prediction cost (`Reading`).
    private(set) var steps = 0

    init(model: TapModel, surpriseWindow: Int = 8, reading: Reading = .windowed) {
        self.model = model
        self.surpriseWindow = max(surpriseWindow, 0)
        self.reading = reading
        scratch = [Float](repeating: 0, count: 3 * model.hidden)
    }

    /// One GRU step, counted.
    private mutating func step(_ state: inout [Float], _ symbol: Int) {
        model.step(&state, symbol: symbol, scratch: &scratch)
        steps += 1
    }

    /// How many prefixes are cached (at most `cacheLimit`).
    var cachedCount: Int { cache.count }

    /// Drops the cache: on hiding and on a field change.
    mutating func clear() {
        cache = [:]
        clock = 0
    }

    /// The field the cache's text came from.
    private var field: UUID?

    /// Binds the cache to `field`, the field current now: a different one (identified or not) drops it
    /// first, so one field's text never serves, or outlives the change to, another.
    mutating func bind(to field: UUID?) {
        guard field != self.field else { return }
        clear()
        self.field = field
    }

    /// Normalized context encoded as symbol ids, so `logProbs(for:)` runs alone and `surprise(for:)` is
    /// computed lazily from the same ids only when an off-centre tap clears the margin.
    struct PreparedContext: Equatable, Sendable {
        fileprivate let ids: [Int]
    }

    /// Normalizes and encodes `text` once for lazy `logProbs(for:)` and `surprise(for:)` evaluation.
    static func prepare(context text: String) -> PreparedContext {
        PreparedContext(ids: encodeNormalized(normalizeContext(text)))
    }

    /// Log probabilities over `output` (a–z, space) of the character after `prepared`, without running the
    /// surprise window.
    mutating func logProbs(for prepared: PreparedContext) -> [Double] {
        logProbs(ids: prepared.ids, prefixes: [prepared.ids.count])[0]
    }

    /// The recent surprise of `prepared`: the mean, over the normalized context's last `surpriseWindow`
    /// letters and spaces, of −log2 P(that character | the context before it); 0 when there are none.
    mutating func surprise(for prepared: PreparedContext) -> Double {
        let ids = prepared.ids
        let taps = ids.indices.filter { ids[$0] <= Self.output.count }.suffix(surpriseWindow)
        guard !taps.isEmpty else { return 0 }
        let rows = logProbs(ids: ids, prefixes: Array(taps))
        var bits = 0.0
        for (row, index) in zip(rows, taps) { bits += -row[ids[index] - 1] / log(2.0) }
        return bits / Double(taps.count)
    }

    /// Log probabilities over `output` (a–z, space) of the character after `context`, the raw text before
    /// the cursor.
    mutating func logProbs(context: String) -> [Double] {
        logProbs(for: Self.prepare(context: context))
    }

    /// `logProbs(context:)` and the recent surprise, from one normalization and one batch of runs. The surprise is
    /// the mean, over the normalized context's last `surpriseWindow` letters and spaces, of
    /// −log2 P(that character | the context before it); 0 when there are none.
    mutating func prediction(context text: String) -> (logProbs: [Double], surprise: Double) {
        let ids = Self.encodeNormalized(Self.normalizeContext(text))
        let taps = ids.indices.filter { ids[$0] <= Self.output.count }.suffix(surpriseWindow)
        let rows = logProbs(ids: ids, prefixes: [ids.count] + taps)
        guard !taps.isEmpty else { return (rows[0], 0) }
        var bits = 0.0
        for (row, index) in zip(rows.dropFirst(), taps) { bits += -row[ids[index] - 1] / log(2.0) }
        return (rows[0], bits / Double(taps.count))
    }

    // MARK: Runs

    /// The rows for the given prefix lengths of `ids`, in that order.
    private mutating func logProbs(ids: [Int], prefixes: [Int]) -> [[Double]] {
        let n = model.contextLength
        var rows: [Int: [Double]] = [:]
        if reading == .rolling {
            rolling(ids: ids, lengths: Set(prefixes).filter { $0 >= n }, into: &rows)
        }
        // Windows: each its own run from a zero state.
        for length in Set(prefixes) where length >= n && reading == .windowed {
            let window = Array(ids[length - n ..< length])
            let key = Self.key(window)
            if let entry = lookUp(key) {
                rows[length] = entry.logProbs
                continue
            }
            var state = model.initialState
            for symbol in window { step(&state, symbol) }
            let logProbs = model.logProbs(state)
            store(key, Entry(logProbs: logProbs, state: nil, used: 0))
            rows[length] = logProbs
        }
        // Message starts: one run from BOS (or the longest cached prefix) through every requested prefix.
        var current: (length: Int, state: [Float])?
        for length in Set(prefixes).filter({ $0 < n }).sorted() {
            let key = Self.key(ids[0 ..< length])
            if let entry = lookUp(key), let state = entry.state {
                rows[length] = entry.logProbs
                current = (length, state)
                continue
            }
            var (position, state) = current.map { ($0.length, $0.state) } ?? start(before: length, ids: ids)
            while position < length {
                step(&state, ids[position])
                position += 1
            }
            let logProbs = model.logProbs(state)
            store(key, Entry(logProbs: logProbs, state: state, used: 0))
            rows[length] = logProbs
            current = (length, state)
        }
        return prefixes.map { rows[$0] ?? [] }
    }

    /// Where the rolling run that reads a context of `length` normalized symbols (at least `contextLength`) starts: the
    /// last multiple of h = `contextLength` / 2 (at least 1) at least h symbols before the end (`Reading.rolling`).
    static func rollingStart(length: Int, contextLength: Int) -> Int {
        let half = max(contextLength / 2, 1)
        return (length / half - 1) * half
    }

    /// `Reading.rolling`'s rows for `lengths` (each at least `contextLength`): each length's run from a zero state at its
    /// `rollingStart`, continued from the longest cached state of the same run, every requested length's state cached.
    private mutating func rolling(ids: [Int], lengths: Set<Int>, into rows: inout [Int: [Double]]) {
        let n = model.contextLength
        var current: (start: Int, length: Int, state: [Float])?
        for length in lengths.sorted() {
            let start = Self.rollingStart(length: length, contextLength: n)
            let key = Self.rollingKey(ids[start ..< length])
            if let entry = lookUp(key), let state = entry.state {
                rows[length] = entry.logProbs
                current = (start, length, state)
                continue
            }
            var position: Int, state: [Float]
            if let run = current, run.start == start {
                (position, state) = (run.length, run.state)
            } else {
                (position, state) = (start, model.initialState)
                for shorter in stride(from: length - 1, to: start, by: -1) {
                    if let cached = lookUp(Self.rollingKey(ids[start ..< shorter]))?.state {
                        (position, state) = (shorter, cached)
                        break
                    }
                }
            }
            while position < length {
                step(&state, ids[position])
                position += 1
            }
            let logProbs = model.logProbs(state)
            store(key, Entry(logProbs: logProbs, state: state, used: 0))
            rows[length] = logProbs
            current = (start, length, state)
        }
    }

    /// A rolling run's key: a mark outside the alphabet, then its symbols, so it never collides with a BOS prefix or a
    /// window.
    private static func rollingKey(_ ids: ArraySlice<Int>) -> String {
        "|" + key(ids)
    }

    /// The longest cached message-start prefix shorter than `length`, or the state after BOS.
    private mutating func start(before length: Int, ids: [Int]) -> (Int, [Float]) {
        for shorter in stride(from: length - 1, through: 0, by: -1) {
            if let state = lookUp(Self.key(ids[0 ..< shorter]))?.state { return (shorter, state) }
        }
        var state = model.initialState
        step(&state, TapModel.bos)
        return (0, state)
    }

    private mutating func lookUp(_ key: String) -> Entry? {
        guard var entry = cache[key] else { return nil }
        clock += 1
        entry.used = clock
        cache[key] = entry
        return entry
    }

    private mutating func store(_ key: String, _ entry: Entry) {
        clock += 1
        var entry = entry
        entry.used = clock
        cache[key] = entry
        while cache.count > Self.cacheLimit, let oldest = cache.min(by: { $0.value.used < $1.value.used })?.key {
            cache[oldest] = nil
        }
    }

    /// Normalized text again: a context shorter than the model's length and a window never collide, as a
    /// window is exactly that long.
    private static func key<C: Collection>(_ ids: C) -> String where C.Element == Int {
        String(String.UnicodeScalarView(ids.map { symbols[$0 - 1] }))
    }

    // MARK: Normalization

    /// 128-byte lookup table mapping each normalized ASCII byte to its 1-based symbol id in `symbols` (default 31 `#`).
    private static let symbolIDTable: [UInt8] = {
        var table = [UInt8](repeating: 31, count: 128)
        for (index, scalar) in symbols.enumerated() where scalar.value < 128 {
            table[Int(scalar.value)] = UInt8(index + 1)
        }
        return table
    }()

    /// 128-byte lookup table mapping each raw ASCII byte (0...127) to its normalized ASCII byte, matching
    /// `normalizeContext`'s Unicode path bit-for-bit without Foundation NFKD.
    private static let asciiNormalizedTable: [UInt8] = {
        var table = [UInt8](repeating: UInt8(ascii: "#"), count: 128)
        for byte in 0 ..< 128 {
            let scalar = Unicode.Scalar(byte)!
            let lower: Unicode.Scalar = (0x41 ... 0x5A).contains(byte) ? Unicode.Scalar(byte + 32)! : scalar
            table[byte] = UInt8(symbol(lower).value)
        }
        return table
    }()

    private static func encodeNormalized(_ context: String) -> [Int] {
        var ids: [Int] = []
        ids.reserveCapacity(context.utf8.count)
        for byte in context.utf8 {
            ids.append(byte < 128 ? Int(symbolIDTable[Int(byte)]) : 31)
        }
        return ids
    }

    /// What the prior sees, from the text before the cursor (`normalize_context`): only the current line
    /// (after the last line break); accents dropped (NFKD, combining marks removed), lowercased, curly
    /// apostrophes and backticks as "'"; a–z, space and "'" kept, digits as "0", `. ! ?` as ".", anything
    /// else as "#"; whitespace runs as one space, leading whitespace dropped, trailing whitespace kept as
    /// one space.
    static func normalizeContext(_ text: String) -> String {
        if let ascii = normalizeASCIIFastPath(text) { return ascii }
        return normalizeContextUnicode(text)
    }

    /// Fast path when the current line (everything after the last `\n` or `\r`) is pure ASCII: skips Foundation's
    /// NFKD decomposition and intermediate `String`/`UnicodeScalarView` allocations. Returns nil if any non-ASCII
    /// byte appears on the current line (including Unicode line breaks U+0085, U+2028, U+2029).
    private static func normalizeASCIIFastPath(_ text: String) -> String? {
        let utf8 = text.utf8
        var lineStart = utf8.endIndex
        while lineStart > utf8.startIndex {
            let previous = utf8.index(before: lineStart)
            let byte = utf8[previous]
            if byte >= 0x80 { return nil }
            if byte == 0x0A || byte == 0x0D { break }
            lineStart = previous
        }
        let line = utf8[lineStart ..< utf8.endIndex]
        if line.isEmpty { return "" }
        let table = asciiNormalizedTable
        var out: [UInt8] = []
        out.reserveCapacity(line.count)
        var pendingSpace = false
        for byte in line {
            let mapped = table[Int(byte)]
            if mapped == 0x20 {
                if !out.isEmpty { pendingSpace = true }
            } else {
                if pendingSpace {
                    out.append(0x20)
                    pendingSpace = false
                }
                out.append(mapped)
            }
        }
        if pendingSpace { out.append(0x20) }
        return String(decoding: out, as: UTF8.self)
    }

    /// Reference Unicode normalization path (also exposed internally for parity testing against the ASCII fast path).
    static func normalizeContextUnicode(_ text: String) -> String {
        let scalars = Array(text.unicodeScalars)
        let start = scalars.lastIndex(where: isLineBreak).map { $0 + 1 } ?? 0
        let line = scalars[start...]
        let decomposed = String(String.UnicodeScalarView(line)).decomposedStringWithCompatibilityMapping
        var folded = String.UnicodeScalarView()
        for scalar in decomposed.unicodeScalars where scalar.properties.canonicalCombiningClass == .notReordered {
            for lower in scalar.properties.lowercaseMapping.unicodeScalars { folded.append(symbol(lower)) }
        }
        let words = String(folded).split(separator: " ")
        let joined = words.joined(separator: " ")
        if !joined.isEmpty, let last = line.last, isSpace(last) { return joined + " " }
        return joined
    }

    private static func symbol(_ scalar: Unicode.Scalar) -> Unicode.Scalar {
        switch scalar {
        case "\u{2019}", "\u{2018}", "`", "\u{2BC}", "'": return "'"
        case "a" ... "z": return scalar
        case ".", "!", "?": return "."
        default:
            if isSpace(scalar) { return " " }
            if let type = scalar.properties.numericType, type == .decimal || type == .digit { return "0" }
            return "#"
        }
    }

    /// Python's line breaks for `normalize_context`: \r\n, \n, \r, U+2028, U+2029, U+0085.
    private static func isLineBreak(_ scalar: Unicode.Scalar) -> Bool {
        ["\n", "\r", "\u{2028}", "\u{2029}", "\u{85}"].contains(scalar)
    }

    /// Python's `str.isspace`: general category Zs, or bidirectional class WS, B or S.
    private static func isSpace(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.value {
        case 0x09 ... 0x0D, 0x1C ... 0x20, 0x85, 0xA0, 0x1680, 0x2000 ... 0x200A, 0x2028, 0x2029, 0x202F, 0x205F, 0x3000:
            return true
        default:
            return false
        }
    }
}
