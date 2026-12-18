import AVFoundation
import CoreGraphics
import CoreText
import DesignCore
import Foundation
import ImageIO
import ScreenNotes
import UniformTypeIdentifiers

/// What a note's movie is, read before its keyframes are chosen.
public struct NoteMovie: Sendable, Equatable {
    /// Seconds.
    public var duration: Double
    /// The video's size in pixels.
    public var size: CGSize
    /// Whether it has a soundtrack.
    public var hasAudio: Bool

    public init(duration: Double, size: CGSize, hasAudio: Bool) {
        self.duration = duration
        self.size = size
        self.hasAudio = hasAudio
    }
}

public enum NoteRenderingFailure: Error, Sendable, Equatable {
    /// The movie has no video, or it could not be read.
    case unreadable
    /// An image could not be written.
    case writeFailed
}

/// Makes a note's images (ARCHITECTURE.md, section 14, "The note", steps 3 and 4): each keyframe decoded from the
/// movie at full size with its marks drawn on it, and the contact sheet.
public struct NoteRenderer: Sendable {
    public init() {}

    /// The movie's length, size and whether it has sound.
    @concurrent
    public func inspect(_ movie: URL) async throws(NoteRenderingFailure) -> NoteMovie {
        let asset = AVURLAsset(url: movie)
        do {
            guard let video = try await asset.loadTracks(withMediaType: .video).first else { throw NoteRenderingFailure.unreadable }
            // The video's own length: the narration may run on after the last frame, and a keyframe needs a frame.
            let (natural, transform, range) = try await video.load(.naturalSize, .preferredTransform, .timeRange)
            let duration = range.end
            let size = natural.applying(transform)
            let audio = try await asset.loadTracks(withMediaType: .audio)
            return NoteMovie(duration: max(duration.seconds, 0), size: CGSize(width: abs(size.width), height: abs(size.height)),
                             hasAudio: !audio.isEmpty)
        } catch {
            throw .unreadable
        }
    }

    /// Writes `frames/frame-NN.png` and `contact-sheet.png` into `folder`.
    /// Encodes keyframe PNGs concurrently with bounded in-flight work and downsamples each frame to contact-sheet
    /// thumbnail size immediately so peak memory never retains all full-resolution keyframes at once.
    @concurrent
    public func render(_ note: ScreenNote, movie: URL, folder: URL) async throws(NoteRenderingFailure) {
        let generator = AVAssetImageGenerator(asset: AVURLAsset(url: movie))
        generator.appliesPreferredTrackTransform = true
        generator.requestedTimeToleranceBefore = .zero
        generator.requestedTimeToleranceAfter = CMTime(value: 1, timescale: 30)
        let frames = folder.appendingPathComponent(ScreenNote.Files.frames, isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: frames, withIntermediateDirectories: true,
                                                    attributes: [.posixPermissions: 0o700])
        } catch {
            throw .writeFailed
        }
        let maxConcurrentEncodes = max(2, min(ProcessInfo.processInfo.activeProcessorCount, 4))
        var thumbnails = [CGImage?](repeating: nil, count: note.keyframes.count)
        do {
            try await withThrowingTaskGroup(of: (Int, CGImage).self) { group in
                var inFlight = 0
                for index in note.keyframes.indices {
                    if inFlight >= maxConcurrentEncodes {
                        if let (doneIndex, thumb) = try await group.next() {
                            thumbnails[doneIndex] = thumb
                        }
                        inFlight -= 1
                    }
                    let keyframe = note.keyframes[index]
                    let time = CMTime(seconds: keyframe.time, preferredTimescale: 600)
                    let decoded: CGImage
                    do {
                        decoded = try await generator.image(at: time).image
                    } catch {
                        // Not exactly there (the last moments of a stream can lack a frame): the nearest frame before it.
                        generator.requestedTimeToleranceBefore = CMTime(value: 1, timescale: 2)
                        defer { generator.requestedTimeToleranceBefore = .zero }
                        do {
                            decoded = try await generator.image(at: time).image
                        } catch {
                            throw NoteRenderingFailure.unreadable
                        }
                    }
                    let drawing = note.drawing(of: index)
                    let destination = frames.appendingPathComponent(Keyframe.fileName(keyframe.number))
                    inFlight += 1
                    group.addTask {
                        guard let image = Self.marked(decoded, display: note.display,
                                                      strokes: drawing.strokes, pins: drawing.pins),
                              let thumb = Self.thumbnail(image) else {
                            throw NoteRenderingFailure.writeFailed
                        }
                        try Self.writePNG(image, to: destination)
                        return (index, thumb)
                    }
                }
                for try await (doneIndex, thumb) in group {
                    thumbnails[doneIndex] = thumb
                }
            }
        } catch let failure as NoteRenderingFailure {
            throw failure
        } catch {
            throw .writeFailed
        }
        let images = thumbnails.compactMap { $0 }
        guard images.count == note.keyframes.count else { throw .writeFailed }
        let captions = note.keyframes.indices.map { note.content(of: $0).said }
        guard let sheet = Self.contactSheet(images, keyframes: note.keyframes, captions: captions) else {
            throw .writeFailed
        }
        try Self.writePNG(sheet, to: folder.appendingPathComponent(ScreenNote.Files.contactSheet))
    }

    // MARK: - Drawing

    static let marker = CGColor(srgbRed: Palette.marker.red, green: Palette.marker.green, blue: Palette.marker.blue,
                                alpha: 1)

    private static func context(width: Int, height: Int) -> CGContext? {
        CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                  space: CGColorSpace(name: CGColorSpace.sRGB)!,
                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    }

    /// The frame with its strokes and pins drawn on it. Places are fractions from the top left; CoreGraphics draws
    /// from the bottom left. Returns `frame` directly when there are no drawable marks, avoiding a full-size copy.
    static func marked(_ frame: CGImage, display: CGSize, strokes: [Stroke], pins: [Pin]) -> CGImage? {
        let width = frame.width, height = frame.height
        let w = Double(width), h = Double(height)
        // Smooth in the same display points as the overlay, then scale the path, leaving the line width in pixels.
        let size = display.width > 0 && display.height > 0 ? display : CGSize(width: w, height: h)
        let toFrame = CGAffineTransform(translationX: 0, y: h).scaledBy(x: w / size.width, y: -h / size.height)
        let ink = CGMutablePath()
        for stroke in strokes {
            let points = stroke.points.map { CGPoint(x: $0.x * size.width, y: $0.y * size.height) }
            ink.addPath(InkPath.smoothed(points), transform: toFrame)
        }
        if ink.isEmpty && pins.isEmpty { return frame }
        guard let context = context(width: width, height: height) else { return nil }
        context.draw(frame, in: CGRect(x: 0, y: 0, width: w, height: h))
        if !ink.isEmpty {
            context.setStrokeColor(marker)
            context.setLineWidth(max(4, w / 400))
            context.setLineCap(.round)
            context.setLineJoin(.round)
            context.addPath(ink)
            context.strokePath()
        }
        let radius = max(14, w / 110)
        for pin in pins {
            let center = CGPoint(x: pin.x * w, y: (1 - pin.y) * h)
            context.setFillColor(marker)
            context.fillEllipse(in: CGRect(x: center.x - radius, y: center.y - radius, width: 2 * radius, height: 2 * radius))
            context.setStrokeColor(CGColor(gray: 1, alpha: 1))
            context.setLineWidth(max(2, radius / 7))
            context.strokeEllipse(in: CGRect(x: center.x - radius, y: center.y - radius, width: 2 * radius, height: 2 * radius))
            draw("\(pin.number)", in: context, centeredAt: center, size: radius * 1.1, color: CGColor(gray: 1, alpha: 1))
        }
        return context.makeImage()
    }

    /// Downsamples `image` to contact-sheet thumbnail width (`ContactSheetLayout.cellWidth`) immediately so the
    /// full-resolution keyframe can be released as soon as its PNG is written.
    static func thumbnail(_ image: CGImage, maxWidth: Double = ContactSheetLayout.cellWidth) -> CGImage? {
        guard Double(image.width) > maxWidth, image.width > 0, image.height > 0 else { return image }
        let aspect = Double(image.height) / Double(image.width)
        let width = Int(maxWidth.rounded())
        let height = max(Int((maxWidth * aspect).rounded()), 1)
        guard let context = context(width: width, height: height) else { return nil }
        context.interpolationQuality = .high
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return context.makeImage()
    }

    /// The keyframes in a grid, each labelled with its number and time, with what was said in its span under that.
    static func contactSheet(_ images: [CGImage], keyframes: [Keyframe], captions: [String]) -> CGImage? {
        guard let first = images.first else { return nil }
        let set = images.indices.map { index in
            index < captions.count ? Caption(captions[index], width: ContactSheetLayout.cellWidth) : nil
        }
        let layout = ContactSheetLayout(count: images.count, frameSize: CGSize(width: first.width, height: first.height),
                                        captionHeights: set.map { $0?.height ?? 0 })
        let width = Int(layout.size.width), height = Int(layout.size.height)
        guard let context = context(width: width, height: height) else { return nil }
        let h = Double(height)
        context.setFillColor(CGColor(srgbRed: Palette.screen.red, green: Palette.screen.green, blue: Palette.screen.blue,
                                     alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: layout.size.width, height: h))
        context.interpolationQuality = .high
        for (index, image) in images.enumerated() {
            let cell = layout.images[index]
            context.draw(image, in: CGRect(x: cell.minX, y: h - cell.maxY, width: cell.width, height: cell.height))
            let label = layout.labels[index]
            let text = "\(keyframes[index].number) · \(ScreenNote.clock(keyframes[index].time))"
            draw(text, in: context, centeredAt: CGPoint(x: label.midX, y: h - label.midY), size: 18,
                 color: CGColor(gray: 1, alpha: 1))
            if let caption = set[index] {
                let place = layout.captions[index]
                caption.draw(in: context, at: CGRect(x: place.minX, y: h - place.maxY, width: place.width,
                                                     height: place.height))
            }
        }
        return context.makeImage()
    }

    /// What was said under a keyframe on the contact sheet: wrapped to the cell, and cut with "…" past `lines` lines.
    struct Caption {
        static let size: Double = 16
        static let lines = 10
        /// Below the text, before the next row's gap.
        static let padding: Double = 6

        let framesetter: CTFramesetter
        let height: Double

        init?(_ text: String, width: Double) {
            let words = text.split(separator: " ")
            guard !words.isEmpty else { return nil }
            let font = CTFontCreateUIFontForLanguage(.system, Self.size, nil)
                ?? CTFontCreateWithName("Helvetica" as CFString, Self.size, nil)
            let line = (CTFontGetAscent(font) + CTFontGetDescent(font) + CTFontGetLeading(font)).rounded(.up)
            let limit = CGSize(width: width, height: line * Double(Self.lines) + line / 2)
            let attributes = [kCTFontAttributeName: font,
                              kCTForegroundColorAttributeName: CGColor(gray: 0.9, alpha: 1)] as [CFString: Any]
            let cfAttributes = attributes as CFDictionary

            func measure(_ candidate: String) -> (framesetter: CTFramesetter, size: CGSize, fitLength: Int, totalLength: Int)? {
                guard let string = CFAttributedStringCreate(nil, candidate as CFString, cfAttributes) else { return nil }
                let framesetter = CTFramesetterCreateWithAttributedString(string)
                var fit = CFRange()
                let size = CTFramesetterSuggestFrameSizeWithConstraints(framesetter, CFRange(), nil, limit, &fit)
                return (framesetter, size, fit.length, CFAttributedStringGetLength(string))
            }

            guard let initial = measure(text) else { return nil }
            if initial.fitLength >= initial.totalLength {
                self.framesetter = initial.framesetter
                height = initial.size.height.rounded(.up) + Self.padding
                return
            }

            // Use `fit.length` from CoreText to jump straight to the last fitting word instead of trimming O(W) words.
            let normalized = words.joined(separator: " ")
            let fitLength: Int
            if normalized.utf16.count < text.utf16.count, let remeasured = measure(normalized) {
                fitLength = remeasured.fitLength >= remeasured.totalLength
                    ? remeasured.totalLength - (words.last?.utf16.count ?? 0)
                    : remeasured.fitLength
            } else {
                fitLength = initial.fitLength
            }

            var wordCount = 0
            var utf16Offset = 0
            for (index, word) in words.enumerated() {
                let endOffset = utf16Offset + (index > 0 ? 1 : 0) + word.utf16.count
                if endOffset <= fitLength {
                    wordCount = index + 1
                    utf16Offset = endOffset
                } else {
                    break
                }
            }
            // At most `words.count - 1` words because the full text did not fit and needs " …".
            var count = min(wordCount, words.count - 1)
            while count > 0 {
                let shown = words.prefix(count).joined(separator: " ") + " …"
                guard let measured = measure(shown) else { return nil }
                if measured.fitLength >= measured.totalLength {
                    self.framesetter = measured.framesetter
                    height = measured.size.height.rounded(.up) + Self.padding
                    return
                }
                count -= 1
            }
            return nil
        }

        func draw(in context: CGContext, at rect: CGRect) {
            let path = CGPath(rect: CGRect(x: rect.minX, y: rect.minY + Self.padding, width: rect.width,
                                           height: rect.height - Self.padding), transform: nil)
            context.textMatrix = .identity
            CTFrameDraw(CTFramesetterCreateFrame(framesetter, CFRange(), path, nil), context)
        }
    }

    private static func draw(_ text: String, in context: CGContext, centeredAt center: CGPoint, size: Double,
                             color: CGColor) {
        let font = CTFontCreateUIFontForLanguage(.emphasizedSystem, size, nil)
            ?? CTFontCreateWithName("Helvetica-Bold" as CFString, size, nil)
        let attributes = [kCTFontAttributeName: font, kCTForegroundColorAttributeName: color] as [CFString: Any]
        guard let string = CFAttributedStringCreate(nil, text as CFString, attributes as CFDictionary) else { return }
        let line = CTLineCreateWithAttributedString(string)
        // The bounds are measured from the context's text position, which the last line drawn moved.
        context.textPosition = .zero
        let bounds = CTLineGetImageBounds(line, context)
        context.textPosition = CGPoint(x: center.x - bounds.width / 2 - bounds.minX,
                                       y: center.y - bounds.height / 2 - bounds.minY)
        CTLineDraw(line, context)
    }

    private static func writePNG(_ image: CGImage, to url: URL) throws(NoteRenderingFailure) {
        guard let destination = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)
        else { throw .writeFailed }
        CGImageDestinationAddImage(destination, image, nil)
        guard CGImageDestinationFinalize(destination) else { throw .writeFailed }
    }
}
