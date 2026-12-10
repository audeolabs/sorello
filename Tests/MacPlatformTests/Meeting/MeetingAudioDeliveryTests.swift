@preconcurrency import AVFoundation
import CoreMedia
@testable import MacPlatform
import MeetingTranscription
import ScreenCaptureKit
import Testing

/// What a meeting's capture makes of the sound buffers ScreenCaptureKit hands it (ARCHITECTURE.md, section 15, "What is
/// heard"), driven with buffers made here, without starting ScreenCaptureKit.
@Suite("Meeting audio delivery")
struct MeetingAudioDeliveryTests {
    /// A presentation time on the host clock, as a stream's buffers carry.
    private func at(_ seconds: Double) -> CMTime { CMTime(seconds: seconds, preferredTimescale: 48_000) }

    /// Everything delivered, once `audio` has finished.
    private func delivered(_ delivery: MeetingAudioDelivery) async -> [MeetingAudio] {
        var all: [MeetingAudio] = []
        for await audio in delivery.audio { all.append(audio) }
        return all
    }

    private func samples(of buffer: AVAudioPCMBuffer) -> [Float] {
        Array(UnsafeBufferPointer(start: buffer.floatChannelData![0], count: Int(buffer.frameLength)))
    }

    @Test("Each speaker's sound becomes 16 kHz mono with its speaker and its time on one clock")
    func bothSpeakers() async throws {
        let delivery = MeetingAudioDelivery()
        let mine = Tone.buffers(rate: 48_000, channels: 2, seconds: 1)
        let theirs = Tone.buffers(rate: 16_000, seconds: 1)
        for index in mine.indices {
            delivery.receive(mine[index], from: .me, at: at(1_000 + Double(index) * 0.01))
            delivery.receive(theirs[index], from: .them, at: at(1_000.25 + Double(index) * 0.01))
        }
        delivery.finish()
        let all = await delivered(delivery)

        #expect(all.allSatisfy { !$0.samples.isEmpty }, "an empty conversion yields nothing")
        let me = all.filter { $0.speaker == .me }, them = all.filter { $0.speaker == .them }
        let heard = me.flatMap(\.samples)
        #expect(abs(heard.count - 16_000) <= 2)
        #expect(abs(Tone.frequency(of: heard) - 440) < 3)
        #expect(them.flatMap(\.samples) == theirs.flatMap(samples(of:)), "16 kHz mono passes through unchanged")

        // The first buffer of either speaker is the clock's zero; every chunk carries its own buffer's time.
        #expect(me.first?.time == 0)
        let theirTimes = them.map(\.time), expected = theirs.indices.map { 0.25 + Double($0) * 0.01 }
        #expect(theirTimes.count == expected.count)
        #expect(zip(theirTimes, expected).allSatisfy { abs($0 - $1) < 1e-6 })
        let buffered = me.dropLast()  // the last is the converter's tail
        #expect(buffered.allSatisfy { chunk in
            mine.indices.contains { abs(chunk.time - Double($0) * 0.01) < 1e-6 }
        })
        #expect(zip(me, me.dropFirst()).allSatisfy { $0.time < $1.time })
    }

    @Test("Whichever speaker is heard first starts the clock")
    func firstOfEitherIsZero() async {
        let delivery = MeetingAudioDelivery()
        delivery.receive(Tone.buffer(rate: 16_000, frames: 160), from: .them, at: at(500))
        delivery.receive(Tone.buffer(rate: 16_000, frames: 160), from: .me, at: at(500.5))
        delivery.receive(Tone.buffer(rate: 16_000, frames: 160), from: .them, at: at(500.75))
        delivery.finish()
        let all = await delivered(delivery)
        #expect(all.map(\.speaker) == [.them, .me, .them])
        #expect(all.map(\.time) == [0, 0.5, 0.75])
    }

    @Test("A format change mid-stream comes out as the conversion makes it")
    func formatChange() async throws {
        let buffers = Tone.buffers(rate: 48_000, seconds: 0.5) + Tone.buffers(rate: 44_100, channels: 2, seconds: 0.5)
        let delivery = MeetingAudioDelivery()
        for (index, buffer) in buffers.enumerated() { delivery.receive(buffer, from: .me, at: at(Double(index) * 0.01)) }
        delivery.finish()
        let heard = await delivered(delivery).flatMap(\.samples)

        let conversion = AudioConversion()
        var expected: [Float] = []
        for buffer in buffers { expected += try conversion.convert(buffer) }
        expected += try conversion.flush()
        #expect(heard == expected)
        #expect(abs(heard.count - 16_000) <= 4)
    }

    @Test("The finish delivers each converter's tail where its sound ended, then the audio finishes")
    func finishFlushesTails() async {
        let delivery = MeetingAudioDelivery()
        for (index, buffer) in Tone.buffers(rate: 48_000, channels: 2, seconds: 0.5).enumerated() {
            delivery.receive(buffer, from: .me, at: at(20 + Double(index) * 0.01))
        }
        for (index, buffer) in Tone.buffers(rate: 44_100, seconds: 0.5).enumerated() {
            delivery.receive(buffer, from: .them, at: at(20.005 + Double(index) * 0.01))
        }
        delivery.finish()
        let all = await delivered(delivery)  // returns only because `audio` finished

        for speaker in MeetingSpeaker.allCases {
            let chunks = all.filter { $0.speaker == speaker }
            #expect(abs(chunks.flatMap(\.samples).count - 8_000) <= 2)
            guard chunks.count >= 2 else { Issue.record("no tail for \(speaker)"); continue }
            let tail = chunks[chunks.count - 1], last = chunks[chunks.count - 2]
            #expect(abs(tail.time - (last.time + Double(last.samples.count) / 16_000)) < 1e-9,
                    "the tail continues the sound before it")
        }
        #expect(all.suffix(2).map(\.speaker).sorted { $0.rawValue < $1.rawValue } == [.me, .them],
                "the tails come last")
    }

    @Test("Nothing is delivered after the finish, and finishing again does nothing")
    func nothingAfterFinish() async {
        let delivery = MeetingAudioDelivery()
        delivery.receive(Tone.buffer(rate: 16_000, frames: 1_600), from: .me, at: at(3))
        delivery.finish()
        delivery.receive(Tone.buffer(rate: 16_000, frames: 1_600), from: .me, at: at(3.1))
        delivery.receive(Tone.buffer(rate: 48_000, frames: 4_800), from: .them, at: at(3.2))
        delivery.finish()
        let all = await delivered(delivery)
        #expect(all.map(\.speaker) == [.me])
        #expect(all.flatMap(\.samples).count == 1_600)
    }

    @Test("The Mac's sound as ScreenCaptureKit sends it, planar 48 kHz stereo, becomes 16 kHz mono")
    func planarSampleBuffers() async throws {
        let delivery = MeetingAudioDelivery()
        for (index, buffer) in Tone.buffers(rate: 48_000, channels: 2, seconds: 1).enumerated() {
            #expect(!buffer.format.isInterleaved)
            delivery.receive(try #require(Tone.sampleBuffer(buffer, at: at(7 + Double(index) * 0.01))), from: .them)
        }
        delivery.finish()
        let all = await delivered(delivery)
        let heard = all.flatMap(\.samples)
        #expect(all.allSatisfy { $0.speaker == .them })
        #expect(all.first?.time == 0)
        #expect(abs(heard.count - 16_000) <= 2)
        #expect(abs(Tone.frequency(of: heard) - 440) < 3)
        #expect(abs(Tone.peak(of: heard) - 0.5) < 0.03)
    }

    @Test("A sample buffer whose data is not ready yet is passed over, and the capture goes on")
    func unreadyIsPassedOver() async throws {
        let delivery = MeetingAudioDelivery()
        let tone = Tone.buffer(rate: 16_000, frames: 160)
        delivery.receive(try #require(Tone.sampleBuffer(tone, at: at(1), ready: false)), from: .me)
        delivery.receive(try #require(Tone.sampleBuffer(tone, at: at(1.5))), from: .me)
        delivery.finish()
        let all = await delivered(delivery)
        #expect(all.map(\.time) == [0])
        #expect(all.flatMap(\.samples).count == 160)
    }

    @Test("A sound buffer that cannot be converted ends the audio, and nothing is delivered after it")
    func unconvertibleEnds() async throws {
        // 16-bit float is linear PCM that no converter takes.
        var description = AudioStreamBasicDescription(
            mSampleRate: 48_000, mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked, mBytesPerPacket: 2, mFramesPerPacket: 1,
            mBytesPerFrame: 2, mChannelsPerFrame: 1, mBitsPerChannel: 16, mReserved: 0)
        let format = try #require(AVAudioFormat(streamDescription: &description))
        let odd = try #require(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 480))
        odd.frameLength = 480

        let delivery = MeetingAudioDelivery()
        delivery.receive(Tone.buffer(rate: 16_000, frames: 160), from: .me, at: at(2))
        delivery.receive(odd, from: .them, at: at(2.01))
        delivery.receive(Tone.buffer(rate: 16_000, frames: 160), from: .me, at: at(2.02))
        let all = await delivered(delivery)  // returns only because `audio` finished, without `finish()`
        #expect(all.map(\.speaker) == [.me])
        #expect(all.flatMap(\.samples).count == 160)
    }

    @Test("A refusal by the system is not permitted; any other failure failed")
    func failures() {
        let refused = NSError(domain: SCStreamErrorDomain, code: SCStreamError.Code.userDeclined.rawValue)
        #expect(MeetingCapture.failure(refused) == .notPermitted)
        for code in [SCStreamError.Code.failedToStart, .missingEntitlements, .failedToStartMicrophoneCapture,
                     .systemStoppedStream, .internalError] {
            #expect(MeetingCapture.failure(NSError(domain: SCStreamErrorDomain, code: code.rawValue)) == .failed)
        }
        #expect(MeetingCapture.failure(NSError(domain: NSOSStatusErrorDomain, code: -3801)) == .failed)
    }
}
