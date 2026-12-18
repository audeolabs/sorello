import AVFoundation
import CoreGraphics
import CoreVideo
import Foundation
@testable import MacPlatform
import ScreenNotes
import Testing

@Suite("Screen note renderer")
struct NoteRendererTests {
    private func solidImage(width: Int, height: Int) throws -> CGImage {
        let context = try #require(CGContext(
            data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.setFillColor(CGColor(srgbRed: 0.1, green: 0.2, blue: 0.3, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        return try #require(context.makeImage())
    }

    @Test("marked returns the original CGImage directly when there are no drawable marks")
    func markedSkipsCopyWhenEmpty() throws {
        let display = CGSize(width: 640, height: 360)
        let frame = try solidImage(width: 640, height: 360)
        let unmarked = try #require(NoteRenderer.marked(frame, display: display, strokes: [], pins: []))
        #expect(unmarked === frame)

        // A single-point stroke is not drawn, so it also skips allocating a new bitmap.
        let degenerate = Stroke(number: 1, points: [TimedPoint(t: 0, x: 0.5, y: 0.5)])
        let stillUnmarked = try #require(NoteRenderer.marked(frame, display: display, strokes: [degenerate], pins: []))
        #expect(stillUnmarked === frame)

        let still = Stroke(number: 1, points: [TimedPoint(t: 0, x: 1, y: 0), TimedPoint(t: 0.5, x: 1, y: 0)])
        let stationary = try #require(NoteRenderer.marked(frame, display: display, strokes: [still], pins: []))
        #expect(stationary === frame)

        // A real stroke or pin draws onto a new CGImage.
        let stroke = Stroke(number: 1, points: [TimedPoint(t: 0, x: 0.1, y: 0.2), TimedPoint(t: 0.5, x: 0.8, y: 0.7)])
        let markedStroke = try #require(NoteRenderer.marked(frame, display: display, strokes: [stroke], pins: []))
        #expect(markedStroke !== frame)
        #expect(markedStroke.width == frame.width && markedStroke.height == frame.height)

        let pin = Pin(number: 1, time: 0.5, x: 0.5, y: 0.5)
        let markedPin = try #require(NoteRenderer.marked(frame, display: display, strokes: [], pins: [pin]))
        #expect(markedPin !== frame)
    }

    @Test("A wobbly underline is smoothed in display points before scaling it to the frame")
    func smoothUnderline() throws {
        let display = CGSize(width: 100, height: 100)
        let frame = try solidImage(width: 400, height: 400)
        let points = (0 ... 20).map { index in
            TimedPoint(t: Double(index) / 60, x: 0.2 + 0.03 * Double(index), y: index.isMultiple(of: 2) ? 0.32 : 0.28)
        }
        let stroke = Stroke(number: 1, points: points)
        let image = try #require(NoteRenderer.marked(frame, display: display, strokes: [stroke], pins: []))
        // The middle sample is 8 px below the intended line on this frame.
        let pixel = try #require(image.cropping(to: CGRect(x: 200, y: 120, width: 1, height: 1)))
        let data = try #require(pixel.dataProvider?.data)
        let red = try #require(CFDataGetBytePtr(data))[0]
        #expect(red > 200)
    }

    @Test("thumbnail downsamples large keyframes to contact-sheet width and preserves small frames")
    func thumbnailDownsamples() throws {
        let large = try solidImage(width: 2560, height: 1600)
        let thumb = try #require(NoteRenderer.thumbnail(large))
        #expect(thumb.width == Int(ContactSheetLayout.cellWidth))
        #expect(thumb.height == 400)

        let small = try solidImage(width: 320, height: 200)
        let unchanged = try #require(NoteRenderer.thumbnail(small))
        #expect(unchanged === small)
    }

    @Test("Caption measures short text, truncates long text via fit.length, and rejects empty text")
    func captionTruncation() throws {
        #expect(NoteRenderer.Caption("", width: ContactSheetLayout.cellWidth) == nil)
        #expect(NoteRenderer.Caption("   ", width: ContactSheetLayout.cellWidth) == nil)

        let short = try #require(NoteRenderer.Caption("Short invented narration line.", width: ContactSheetLayout.cellWidth))
        #expect(short.height > NoteRenderer.Caption.padding)

        let longText = Array(repeating: "Invented narration words describing the problem on screen.", count: 80)
            .joined(separator: " ")
        let truncated = try #require(NoteRenderer.Caption(longText, width: ContactSheetLayout.cellWidth))
        // Must fit within 10 lines + padding.
        #expect(truncated.height <= 300)
    }

    @Test("render writes all keyframes concurrently and builds a matching contact sheet")
    func rendersSyntheticMovie() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("note-render-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let movieURL = dir.appendingPathComponent("recording.mov")
        try writeSyntheticMovie(to: movieURL, width: 1280, height: 720, seconds: 4)

        let renderer = NoteRenderer()
        let info = try await renderer.inspect(movieURL)
        #expect(info.size == CGSize(width: 1280, height: 720))
        #expect(info.duration >= 3.5)

        let stroke = Stroke(number: 1, points: [TimedPoint(t: 0.5, x: 0.2, y: 0.2), TimedPoint(t: 1.0, x: 0.6, y: 0.6)])
        let pin = Pin(number: 1, time: 2.5, x: 0.7, y: 0.4)
        let note = ScreenNote(startedAt: Date(), duration: info.duration, display: CGSize(width: 1280, height: 720),
                              frameSize: info.size, marks: NoteMarks(strokes: [stroke], pins: [pin], clicks: []),
                              words: [NoteWord(time: 0.2, text: "First"), NoteWord(time: 2.0, text: "Second.")],
                              narration: .transcribed)
        try await renderer.render(note, movie: movieURL, folder: dir)

        let framesDir = dir.appendingPathComponent(ScreenNote.Files.frames)
        for kf in note.keyframes {
            let path = framesDir.appendingPathComponent(Keyframe.fileName(kf.number)).path
            #expect(FileManager.default.fileExists(atPath: path))
        }
        let sheetURL = dir.appendingPathComponent(ScreenNote.Files.contactSheet)
        #expect(FileManager.default.fileExists(atPath: sheetURL.path))
    }

    private func writeSyntheticMovie(to url: URL, width: Int, height: Int, seconds: Int) throws {
        let writer = try AVAssetWriter(outputURL: url, fileType: .mov)
        let settings: [String: Any] = [
            AVVideoCodecKey: AVVideoCodecType.h264,
            AVVideoWidthKey: width,
            AVVideoHeightKey: height,
        ]
        let input = AVAssetWriterInput(mediaType: .video, outputSettings: settings)
        input.expectsMediaDataInRealTime = false
        let adaptor = AVAssetWriterInputPixelBufferAdaptor(
            assetWriterInput: input,
            sourcePixelBufferAttributes: [
                kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
                kCVPixelBufferWidthKey as String: width,
                kCVPixelBufferHeightKey as String: height,
            ])
        writer.add(input)
        writer.startWriting()
        writer.startSession(atSourceTime: .zero)
        let fps = 10
        for frame in 0 ..< (seconds * fps) {
            while !input.isReadyForMoreMediaData { Thread.sleep(forTimeInterval: 0.002) }
            var pixelBuffer: CVPixelBuffer?
            CVPixelBufferCreate(nil, width, height, kCVPixelFormatType_32BGRA, nil, &pixelBuffer)
            if let buffer = pixelBuffer {
                adaptor.append(buffer, withPresentationTime: CMTime(value: CMTimeValue(frame), timescale: CMTimeScale(fps)))
            }
        }
        input.markAsFinished()
        let semaphore = DispatchSemaphore(value: 0)
        writer.finishWriting { semaphore.signal() }
        semaphore.wait()
        #expect(writer.status == .completed)
    }
}
