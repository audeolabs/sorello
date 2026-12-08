import Foundation

/// `SwipeBundle` and `BundleModelLoader`: the bundle's `bundle.json` is decoded section by section, and each
/// keyboard model loads off the main thread, at most once in flight, and is installed on the main thread
/// (ARCHITECTURE.md, "Soft key edges"). Invented manifests and models only.
enum BundleModelLoaderTests {
    static var tests: [TestCase] {
        [
            ("eachSectionDecodesOnItsOwn", testEachSectionDecodesOnItsOwn),
            ("anUnreadableManifestIsNoBundle", testAnUnreadableManifestIsNoBundle),
            ("loadsOffTheMainThreadAndInstallsOnIt", isolated(testLoadsOffTheMainThreadAndInstallsOnIt)),
            ("askingAgainWhileLoadingStartsNothing", isolated(testAskingAgainWhileLoadingStartsNothing)),
            ("askingForNoneDropsTheModelAtOnce", isolated(testAskingForNoneDropsTheModelAtOnce)),
            ("aFailedLoadInstallsNothingAndLoadsAgain", isolated(testAFailedLoadInstallsNothingAndLoadsAgain)),
            ("aBundleWithoutItsManifestLoadsNothing", isolated(testABundleWithoutItsManifestLoadsNothing)),
            ("twoOwnersShareOneInFlightLoad", isolated(testTwoOwnersShareOneInFlightLoad)),
            ("secondOwnerReusesCachedModelSynchronously", isolated(testSecondOwnerReusesCachedModelSynchronously)),
            ("turningOffDropsModelForEveryOwner", isolated(testTurningOffDropsModelForEveryOwner)),
            ("unregisteredOwnerLeavesCacheWarmAndGetsNoFutureInstalls", isolated(testUnregisteredOwnerLeavesCacheWarmAndGetsNoFutureInstalls)),
            ("switchingSourcesDropsOldAndInstallsNewForNewOwner", isolated(testSwitchingSourcesDropsOldAndInstallsNewForNewOwner)),
            ("offThenOnWhileLoadingAcrossOwnersInstallsOnlyToReaskingOwner", isolated(testOffThenOnWhileLoadingAcrossOwnersInstallsOnlyToReaskingOwner)),
            ("multiOwnerFailedLoadRetriesCleanly", isolated(testMultiOwnerFailedLoadRetriesCleanly)),
            ("unregisterWhileLoadingSkipsInstall", isolated(testUnregisterWhileLoadingSkipsInstall)),
            ("reentrantInstallAndSourceSwitchStayConsistent", isolated(testReentrantInstallAndSourceSwitchStayConsistent)),
            ("evictDropsCachedModelAcrossAllOwnersAndAllowsReload", isolated(testEvictDropsCachedModelAcrossAllOwnersAndAllowsReload)),
            ("evictDiscardsInFlightLoadAndAllowsSubsequentReload", isolated(testEvictDiscardsInFlightLoadAndAllowsSubsequentReload)),
            ("evictThenReRequestWhileStillLoadingReusesInFlightLoad", isolated(testEvictThenReRequestWhileStillLoadingReusesInFlightLoad)),
        ]
    }

    private static func isolated(_ body: @escaping @MainActor () -> Void) -> () -> Void {
        { MainActor.assumeIsolated { body() } }
    }

    private static let decode = #""decode": {"beam": 4, "top_k": 3, "length_power": 0.5, "freq_weight": 0.01, "length_bonus": 0.25}"#
    private static let tap = #""tap": {"format": 1, "models": {"67k": "tap/b.bin"}, "default_model": "67k", "touch": {"sigma": 0.3, "ratio": 1.2, "offset_y": 0.15, "tail_weight": 0.1, "tail_scale": 3.0, "space_spread": 0.5}, "rule": {"centre": 0.6, "margin": 3.0, "max_surprise": 3.0, "surprise_window": 8}}"#
    private static let autocorrect = #""autocorrect": {"format": 1, "lexicon": "autocorrect/lexicon.lfwl", "models": {"w0": {"kind": "unigram"}}, "default_model": "w0", "presets": {"w0": {"balanced": {"p_omit": 0.02, "p_insert": 0.03, "p_transpose": 0.004, "max_edits": 2, "max_edits_short": 1, "short_length": 4, "min_length": 2, "lm_weight": 0.8, "log_oov": -9.0, "margin_oov": 4.0, "margin_known": null, "margin_apostrophe": 50.0, "w_repeat": 0.4, "w_slip": 0.35}}}, "default_preset": "balanced"}"#

    /// A `bundle.json` with the given sections after the format and files.
    private static func manifest(_ sections: String...) -> Data {
        Data(#"{"format": 1, "files": {"lexicon.bin": "00"}\#(sections.map { ", " + $0 }.joined())}"#.utf8)
    }

    /// A temporary bundle directory holding `manifest` (none when nil); removed after `body`.
    private static func withBundle(_ manifest: Data?, _ body: (URL) -> Void) {
        let directory = TestSupport.makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        if let manifest { try! manifest.write(to: directory.appendingPathComponent("bundle.json")) }
        body(directory)
    }

    private static func testEachSectionDecodesOnItsOwn() {
        withBundle(manifest(decode, tap, autocorrect)) { directory in
            let bundle = SwipeBundle(directory: directory)
            TestSupport.expectEqual(bundle?.directory, directory)
            TestSupport.expectEqual(bundle?.swipe, SwipeDecodeConfig(beam: 4, topK: 3, lengthPower: 0.5, freqWeight: 0.01, lengthBonus: 0.25))
            TestSupport.expectEqual(bundle?.tap?.defaultModel, "67k")
            TestSupport.expectEqual(bundle?.tap, try! SoftKeyEdgesManifest.decode(from: manifest(decode, tap)))
            TestSupport.expectEqual(bundle?.autocorrect?.defaultModel, "w0")
        }
        // An invalid section turns off only its own feature.
        withBundle(manifest(#""decode": {"beam": 0}"#, #""tap": {"format": 2}"#, autocorrect)) { directory in
            let bundle = SwipeBundle(directory: directory)
            TestSupport.expect(bundle != nil, "no bundle")
            TestSupport.expectEqual(bundle?.swipe, nil)
            TestSupport.expectEqual(bundle?.tap, nil)
            TestSupport.expectEqual(bundle?.autocorrect?.defaultModel, "w0")
        }
        withBundle(manifest(decode, #""autocorrect": {"format": 1}"#)) { directory in
            let bundle = SwipeBundle(directory: directory)
            TestSupport.expect(bundle?.swipe != nil, "swipe settings rejected")
            TestSupport.expectEqual(bundle?.tap, nil)
            TestSupport.expectEqual(bundle?.autocorrect, nil)
        }
        // `decoded(at:)` reads any bundle but the keyboard's own afresh.
        withBundle(manifest(decode)) { directory in
            TestSupport.expect(SwipeBundle.decoded(at: directory)?.swipe != nil, "not decoded")
            try! manifest(#""decode": {"beam": 0}"#).write(to: directory.appendingPathComponent("bundle.json"))
            TestSupport.expect(SwipeBundle.decoded(at: directory)?.swipe == nil, "not read again")
        }
    }

    private static func testAnUnreadableManifestIsNoBundle() {
        withBundle(nil) { directory in
            TestSupport.expect(SwipeBundle(directory: directory) == nil, "a directory without bundle.json is a bundle")
            TestSupport.expect(SwipeBundle.decoded(at: directory) == nil, "a directory without bundle.json is a bundle")
        }
        // Not JSON: still a bundle, with every section off.
        withBundle(Data("not json".utf8)) { directory in
            let bundle = SwipeBundle(directory: directory)
            TestSupport.expect(bundle != nil && bundle?.swipe == nil && bundle?.tap == nil && bundle?.autocorrect == nil,
                               "sections from an invalid manifest")
        }
    }

    /// What the owner was handed, in order.
    @MainActor
    private final class Installs {
        var models: [String?] = []
    }

    /// A load that records its calls and whether it ran on the main thread, waits for `gate` when given, and
    /// returns `results[n]` from its nth call (the last one from then on).
    private final class FakeLoad: @unchecked Sendable {
        let calls = Locked<[Bool]>([])
        let bundles = Locked<[URL]>([])
        let gate: DispatchSemaphore?
        let results: [String?]

        init(results: [String?], gated: Bool = false) {
            self.results = results
            gate = gated ? DispatchSemaphore(value: 0) : nil
        }

        func callAsFunction(_ bundle: SwipeBundle) -> String? {
            let call = calls.update { calls in
                calls.append(Thread.isMainThread)
                return calls.count - 1
            }
            bundles.update { $0.append(bundle.directory) }
            gate?.wait()
            return results[min(call, results.count - 1)]
        }
    }

    @MainActor
    private static func testLoadsOffTheMainThreadAndInstallsOnIt() {
        withBundle(manifest(decode)) { directory in
            let loader = BundleModelLoader<String>()
            let installs = Installs()
            let load = FakeLoad(results: ["model"])
            var installedOnMain: [Bool] = []
            loader.request(directory, load: { load($0) }) { model in
                installedOnMain.append(Thread.isMainThread)
                installs.models.append(model)
            }
            TestSupport.expect(installs.models.isEmpty, "installed before loading")
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installs.models == ["model"] }, "not installed")
            TestSupport.expectEqual(load.calls.current, [false])
            TestSupport.expectEqual(load.bundles.current, [directory])
            TestSupport.expectEqual(installedOnMain, [true])
            // Held: asking again loads nothing.
            loader.request(directory, load: { load($0) }) { installs.models.append($0) }
            TestSupport.expect(!TestSupport.waitUntil(timeout: 0.2) { load.calls.current.count > 1 }, "loaded again")
            TestSupport.expectEqual(installs.models, ["model"])
        }
    }

    @MainActor
    private static func testAskingAgainWhileLoadingStartsNothing() {
        withBundle(manifest(decode)) { directory in
            let loader = BundleModelLoader<String>()
            let installs = Installs()
            let load = FakeLoad(results: ["model"], gated: true)
            for _ in 0 ..< 3 { loader.request(directory, load: { load($0) }) { installs.models.append($0) } }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { load.calls.current.count == 1 }, "not loading")
            load.gate?.signal()
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installs.models == ["model"] }, "not installed once")
            TestSupport.expectEqual(load.calls.current.count, 1)
        }
    }

    @MainActor
    private static func testAskingForNoneDropsTheModelAtOnce() {
        withBundle(manifest(decode)) { directory in
            let loader = BundleModelLoader<String>()
            let installs = Installs()
            let load = FakeLoad(results: ["model"])
            loader.request(directory, load: { load($0) }) { installs.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installs.models == ["model"] }, "not installed")
            loader.request(nil, load: { load($0) }) { installs.models.append($0) }
            TestSupport.expectEqual(installs.models, ["model", nil])
            // Nothing held: asking for none again drops nothing.
            loader.request(nil, load: { load($0) }) { installs.models.append($0) }
            TestSupport.expectEqual(installs.models, ["model", nil])
            // Wanted again: loaded again.
            loader.request(directory, load: { load($0) }) { installs.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installs.models == ["model", nil, "model"] }, "not reloaded")
            TestSupport.expectEqual(load.calls.current.count, 2)
        }
    }

    @MainActor
    private static func testAFailedLoadInstallsNothingAndLoadsAgain() {
        withBundle(manifest(decode)) { directory in
            let loader = BundleModelLoader<String>()
            let installs = Installs()
            let load = FakeLoad(results: [nil, "model"])
            loader.request(directory, load: { load($0) }) { installs.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { load.calls.current.count == 1 }, "not loading")
            // Asking again starts nothing while the failed load is in flight, then loads once it has ended.
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) {
                loader.request(directory, load: { load($0) }) { installs.models.append($0) }
                return load.calls.current.count == 2
            }, "not loaded again")
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installs.models == ["model"] }, "not installed")
            TestSupport.expectEqual(load.calls.current.count, 2)
        }
    }

    @MainActor
    private static func testABundleWithoutItsManifestLoadsNothing() {
        withBundle(nil) { directory in
            let loader = BundleModelLoader<String>()
            let installs = Installs()
            let load = FakeLoad(results: ["model"])
            loader.request(directory, load: { load($0) }) { installs.models.append($0) }
            TestSupport.expect(!TestSupport.waitUntil(timeout: 0.3) { !installs.models.isEmpty }, "installed without a manifest")
            TestSupport.expectEqual(load.calls.current.count, 0)
            // Once bundle.json is there, the next request loads: the first ended without installing.
            try! manifest(decode).write(to: directory.appendingPathComponent("bundle.json"))
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) {
                loader.request(directory, load: { load($0) }) { installs.models.append($0) }
                return load.calls.current.count == 1
            }, "not loaded")
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installs.models == ["model"] }, "not installed")
        }
    }

    @MainActor
    private static func testTwoOwnersShareOneInFlightLoad() {
        withBundle(manifest(decode)) { directory in
            let loader = BundleModelLoader<String>()
            let ownerA = UUID(), ownerB = UUID()
            let installsA = Installs(), installsB = Installs()
            let load = FakeLoad(results: ["model"], gated: true)
            loader.request(for: ownerA, directory, load: { load($0) }) { installsA.models.append($0) }
            loader.request(for: ownerB, directory, load: { load($0) }) { installsB.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { load.calls.current.count == 1 }, "not loading")
            load.gate?.signal()
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) {
                installsA.models == ["model"] && installsB.models == ["model"]
            }, "both owners did not receive the single load")
            TestSupport.expectEqual(load.calls.current.count, 1)
        }
    }

    @MainActor
    private static func testSecondOwnerReusesCachedModelSynchronously() {
        withBundle(manifest(decode)) { directory in
            let loader = BundleModelLoader<String>()
            let ownerA = UUID(), ownerB = UUID()
            let installsA = Installs(), installsB = Installs()
            let load = FakeLoad(results: ["model"])
            loader.request(for: ownerA, directory, load: { load($0) }) { installsA.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installsA.models == ["model"] }, "A not installed")
            // Second controller appears after load finished: receives cached model synchronously with zero reload.
            loader.request(for: ownerB, directory, load: { load($0) }) { installsB.models.append($0) }
            TestSupport.expectEqual(installsB.models, ["model"])
            TestSupport.expectEqual(load.calls.current.count, 1)
            // Re-requesting by B does not reinstall or reload.
            loader.request(for: ownerB, directory, load: { load($0) }) { installsB.models.append($0) }
            TestSupport.expectEqual(installsB.models, ["model"])
            TestSupport.expectEqual(installsA.models, ["model"])
            TestSupport.expectEqual(load.calls.current.count, 1)
        }
    }

    @MainActor
    private static func testTurningOffDropsModelForEveryOwner() {
        withBundle(manifest(decode)) { directory in
            let loader = BundleModelLoader<String>()
            let ownerA = UUID(), ownerB = UUID()
            let installsA = Installs(), installsB = Installs()
            let load = FakeLoad(results: ["model1", "model2"])
            loader.request(for: ownerA, directory, load: { load($0) }) { installsA.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installsA.models == ["model1"] }, "A not installed")
            loader.request(for: ownerB, directory, load: { load($0) }) { installsB.models.append($0) }
            TestSupport.expectEqual(installsB.models, ["model1"])
            // Turning the setting off on B drops the cached model in both A and B immediately.
            loader.request(for: ownerB, nil, load: { load($0) }) { installsB.models.append($0) }
            TestSupport.expectEqual(installsA.models, ["model1", nil])
            TestSupport.expectEqual(installsB.models, ["model1", nil])
            // Turning it back on reloads for B only; A receives the new cached model when A next requests it.
            loader.request(for: ownerB, directory, load: { load($0) }) { installsB.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installsB.models == ["model1", nil, "model2"] }, "B not reloaded")
            TestSupport.expectEqual(installsA.models, ["model1", nil])
            TestSupport.expectEqual(load.calls.current.count, 2)
            loader.request(for: ownerA, directory, load: { load($0) }) { installsA.models.append($0) }
            TestSupport.expectEqual(installsA.models, ["model1", nil, "model2"])
            TestSupport.expectEqual(load.calls.current.count, 2)
        }
    }

    @MainActor
    private static func testUnregisteredOwnerLeavesCacheWarmAndGetsNoFutureInstalls() {
        withBundle(manifest(decode)) { directory in
            let loader = BundleModelLoader<String>()
            let ownerA = UUID(), ownerB = UUID()
            let installsA = Installs(), installsB = Installs()
            let load = FakeLoad(results: ["model"])
            loader.request(for: ownerA, directory, load: { load($0) }) { installsA.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installsA.models == ["model"] }, "A not installed")
            // A deallocates and unregisters before B appears: cache stays warm for B.
            loader.unregister(ownerA)
            loader.request(for: ownerB, directory, load: { load($0) }) { installsB.models.append($0) }
            TestSupport.expectEqual(installsB.models, ["model"])
            TestSupport.expectEqual(load.calls.current.count, 1)
            // Dropping on B does not call A's unregistered closure.
            loader.request(for: ownerB, nil, load: { load($0) }) { installsB.models.append($0) }
            TestSupport.expectEqual(installsA.models, ["model"])
            TestSupport.expectEqual(installsB.models, ["model", nil])
        }
    }

    @MainActor
    private static func testSwitchingSourcesDropsOldAndInstallsNewForNewOwner() {
        withBundle(manifest(decode)) { dirA in
            withBundle(manifest(decode)) { dirB in
                let loader = BundleModelLoader<String>()
                let ownerA = UUID(), ownerB = UUID()
                let installsA = Installs(), installsB = Installs()
                let load = FakeLoad(results: ["mA", "mB"])
                loader.request(for: ownerA, dirA, load: { load($0) }) { installsA.models.append($0) }
                TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installsA.models == ["mA"] }, "A not installed")
                loader.request(for: ownerB, dirB, load: { load($0) }) { installsB.models.append($0) }
                TestSupport.expectEqual(installsA.models, ["mA", nil])
                TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installsB.models == ["mB"] }, "B not installed")
                TestSupport.expectEqual(installsA.models, ["mA", nil])
                TestSupport.expectEqual(load.calls.current.count, 2)
            }
        }
    }

    @MainActor
    private static func testOffThenOnWhileLoadingAcrossOwnersInstallsOnlyToReaskingOwner() {
        withBundle(manifest(decode)) { directory in
            let loader = BundleModelLoader<String>()
            let ownerA = UUID(), ownerB = UUID()
            let installsA = Installs(), installsB = Installs()
            let load = FakeLoad(results: ["model"], gated: true)
            loader.request(for: ownerA, directory, load: { load($0) }) { installsA.models.append($0) }
            loader.request(for: ownerB, directory, load: { load($0) }) { installsB.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { load.calls.current.count == 1 }, "not loading")
            // B turns off while load is in flight, then A requests again before load completes.
            loader.request(for: ownerB, nil, load: { load($0) }) { installsB.models.append($0) }
            loader.request(for: ownerA, directory, load: { load($0) }) { installsA.models.append($0) }
            load.gate?.signal()
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installsA.models == ["model"] }, "A did not get in-flight load")
            TestSupport.expectEqual(installsB.models, [])
            TestSupport.expectEqual(load.calls.current.count, 1)
        }
    }

    @MainActor
    private static func testMultiOwnerFailedLoadRetriesCleanly() {
        withBundle(manifest(decode)) { directory in
            let loader = BundleModelLoader<String>()
            let ownerA = UUID(), ownerB = UUID()
            let installsA = Installs(), installsB = Installs()
            let load = FakeLoad(results: [nil, "recovered"])
            loader.request(for: ownerA, directory, load: { load($0) }) { installsA.models.append($0) }
            loader.request(for: ownerB, directory, load: { load($0) }) { installsB.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { load.calls.current.count == 1 }, "first load did not run")
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) {
                loader.request(for: ownerB, directory, load: { load($0) }) { installsB.models.append($0) }
                return load.calls.current.count == 2
            }, "retry did not start after failed load")
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) {
                installsA.models == ["recovered"] && installsB.models == ["recovered"]
            }, "owners did not receive recovered model")
            TestSupport.expectEqual(load.calls.current.count, 2)
        }
    }

    @MainActor
    private static func testUnregisterWhileLoadingSkipsInstall() {
        withBundle(manifest(decode)) { directory in
            let loader = BundleModelLoader<String>()
            let ownerA = UUID(), ownerB = UUID()
            let installsA = Installs(), installsB = Installs()
            let load = FakeLoad(results: ["model"], gated: true)
            loader.request(for: ownerA, directory, load: { load($0) }) { installsA.models.append($0) }
            loader.request(for: ownerB, directory, load: { load($0) }) { installsB.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { load.calls.current.count == 1 }, "not loading")
            loader.unregister(ownerA)
            load.gate?.signal()
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installsB.models == ["model"] }, "B not installed")
            TestSupport.expectEqual(installsA.models, [])
        }
    }

    @MainActor
    private static func testReentrantInstallAndSourceSwitchStayConsistent() {
        withBundle(manifest(decode)) { dirA in
            withBundle(manifest(decode)) { dirB in
                // 1. Re-entrant request(nil) inside install(loaded) prevents stale install on remaining subscribers.
                let loader = BundleModelLoader<String>()
                let ownerA = UUID(), ownerB = UUID()
                let installsA = Installs(), installsB = Installs()
                let load1 = FakeLoad(results: ["m1"], gated: true)
                loader.request(for: ownerA, dirA, load: { load1($0) }) { model in
                    installsA.models.append(model)
                    if model != nil {
                        loader.request(for: ownerA, nil, load: { load1($0) }) { installsA.models.append($0) }
                    }
                }
                loader.request(for: ownerB, dirA, load: { load1($0) }) { model in
                    installsB.models.append(model)
                    if model != nil {
                        loader.request(for: ownerB, nil, load: { load1($0) }) { installsB.models.append($0) }
                    }
                }
                TestSupport.expect(TestSupport.waitUntil(timeout: 5) { load1.calls.current.count == 1 }, "not loading")
                load1.gate?.signal()
                TestSupport.expect(TestSupport.waitUntil(timeout: 5) {
                    (installsA.models == ["m1", nil] && installsB.models.isEmpty)
                        || (installsB.models == ["m1", nil] && installsA.models.isEmpty)
                }, "re-entrant drop inside install did not stop later subscriber")

                // 2. Re-entrant request(nil) inside install(nil) during a source switch must not spawn a stale load.
                let loader2 = BundleModelLoader<String>()
                let ownerC = UUID(), ownerD = UUID()
                let installsC = Installs(), installsD = Installs()
                let load2 = FakeLoad(results: ["mA", "mB"])
                loader2.request(for: ownerC, dirA, load: { load2($0) }) { model in
                    installsC.models.append(model)
                    if model == nil {
                        loader2.request(for: ownerC, nil, load: { load2($0) }) { installsC.models.append($0) }
                    }
                }
                TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installsC.models == ["mA"] }, "C not installed")
                loader2.request(for: ownerD, dirB, load: { load2($0) }) { installsD.models.append($0) }
                TestSupport.expect(!TestSupport.waitUntil(timeout: 0.2) { load2.calls.current.count > 1 },
                                   "re-entrant nil during source switch still started stale load for dirB")
                TestSupport.expectEqual(installsC.models, ["mA", nil])
                TestSupport.expectEqual(installsD.models, [])
            }
        }
    }

    @MainActor
    private static func testEvictDropsCachedModelAcrossAllOwnersAndAllowsReload() {
        withBundle(manifest(decode)) { directory in
            let loader = BundleModelLoader<String>()
            let ownerA = UUID(), ownerB = UUID()
            let installsA = Installs(), installsB = Installs()
            let load = FakeLoad(results: ["model1", "model2"])
            loader.request(for: ownerA, directory, load: { load($0) }) { installsA.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installsA.models == ["model1"] }, "A not installed")
            loader.request(for: ownerB, directory, load: { load($0) }) { installsB.models.append($0) }
            TestSupport.expectEqual(installsB.models, ["model1"])
            // Memory warning evicts cached model across all owners; a repeated warning is a no-op.
            loader.evict()
            loader.evict()
            TestSupport.expectEqual(installsA.models, ["model1", nil])
            TestSupport.expectEqual(installsB.models, ["model1", nil])
            // Next viewWillAppear reloads cleanly off the main thread.
            loader.request(for: ownerA, directory, load: { load($0) }) { installsA.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installsA.models == ["model1", nil, "model2"] }, "not reloaded after evict")
            TestSupport.expectEqual(load.calls.current.count, 2)
            // Second owner receives the reloaded model synchronously.
            loader.request(for: ownerB, directory, load: { load($0) }) { installsB.models.append($0) }
            TestSupport.expectEqual(installsB.models, ["model1", nil, "model2"])
            TestSupport.expectEqual(load.calls.current.count, 2)
        }
    }

    @MainActor
    private static func testEvictDiscardsInFlightLoadAndAllowsSubsequentReload() {
        withBundle(manifest(decode)) { directory in
            let loader = BundleModelLoader<String>()
            let ownerA = UUID()
            let installsA = Installs()
            let load = FakeLoad(results: ["discarded", "reloaded"], gated: true)
            loader.request(for: ownerA, directory, load: { load($0) }) { installsA.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { load.calls.current.count == 1 }, "not loading")
            // Memory warning arrives before the load finishes.
            loader.evict()
            load.gate?.signal()
            // Wait deterministically for the discarded load to finish on @MainActor before requesting again.
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { !loader.isLoading }, "in-flight load never completed")
            TestSupport.expectEqual(installsA.models, [])
            // Next appearance starts one fresh load and installs it.
            loader.request(for: ownerA, directory, load: { load($0) }) { installsA.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { load.calls.current.count == 2 }, "fresh load did not start")
            load.gate?.signal()
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installsA.models == ["reloaded"] }, "reloaded model not installed")
            TestSupport.expectEqual(load.calls.current.count, 2)
        }
    }

    @MainActor
    private static func testEvictThenReRequestWhileStillLoadingReusesInFlightLoad() {
        withBundle(manifest(decode)) { directory in
            let loader = BundleModelLoader<String>()
            let ownerA = UUID(), ownerB = UUID()
            let installsA = Installs(), installsB = Installs()
            let load = FakeLoad(results: ["reused"], gated: true)
            loader.request(for: ownerA, directory, load: { load($0) }) { installsA.models.append($0) }
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { load.calls.current.count == 1 }, "not loading")
            // Memory warning evicts while load is still in flight; controller B then re-requests before load ends.
            loader.evict()
            loader.request(for: ownerB, directory, load: { load($0) }) { installsB.models.append($0) }
            load.gate?.signal()
            TestSupport.expect(TestSupport.waitUntil(timeout: 5) { installsB.models == ["reused"] }, "B did not receive reused load")
            TestSupport.expectEqual(installsA.models, [])
            TestSupport.expectEqual(load.calls.current.count, 1)
        }
    }
}
