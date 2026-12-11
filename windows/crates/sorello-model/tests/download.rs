//! The download, driven through a server of the tests' own: what it asks for, what it keeps, how it goes on, and
//! the four ways it fails.

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Behaviour, Harness, SOURCE, Scratch, Server, harness, model_files};
use sorello_model::{Download, DownloadFailure, DownloadSetup, DownloadState, ModelStore};

const PATIENT: Duration = Duration::from_secs(5);
const EXPORT: &str = "export.safetensors";

fn run(name: &str, server_plan: impl FnOnce(&Server)) -> (Scratch, Harness) {
    let scratch = Scratch::new(name);
    let files = model_files();
    let server = Server::with(&files);
    server_plan(&server);
    let h = harness(scratch.path(), &files, server, PATIENT, None);
    (scratch, h)
}

fn states(h: &Harness) -> Vec<DownloadState> {
    h.states.try_iter().collect()
}

fn header<'a>(request: &'a sorello_model::Request, name: &str) -> Option<&'a str> {
    request
        .headers
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, v)| v.as_str())
}

#[test]
fn a_download_fetches_the_manifest_first_then_every_file_and_installs_the_model() {
    let (_scratch, h) = run("whole", |_| {});
    assert_eq!(h.download.state(), DownloadState::Absent);
    assert_eq!(h.download.size(), h.store.pin().size());
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    assert!(h.store.is_installed());

    let urls: Vec<String> = h.server.requests().iter().map(|r| r.url.clone()).collect();
    let expected: Vec<String> = [
        "manifest.json",
        EXPORT,
        "tokenizer/tokenizer.model",
        "tokenizer/tokenizer.vocab",
        "tokenizer/vocab.txt",
    ]
    .iter()
    .map(|p| format!("{SOURCE}/{p}"))
    .collect();
    assert_eq!(urls, expected);
    for request in h.server.requests() {
        // Exactly these headers, and no range for a file not begun.
        assert_eq!(
            request.headers,
            [
                ("User-Agent", "Sorello/0.0.1".to_owned()),
                ("Accept-Language", "en".to_owned())
            ]
        );
    }
    for (path, bytes) in model_files() {
        assert_eq!(
            std::fs::read(h.store.directory().join(&path)).unwrap(),
            bytes,
            "{path}"
        );
    }

    let seen = states(&h);
    assert_eq!(
        seen.first(),
        Some(&DownloadState::Downloading { received: 0 })
    );
    assert_eq!(seen.last(), Some(&DownloadState::Installed));
    let mut last = 0;
    for state in &seen[..seen.len() - 1] {
        let DownloadState::Downloading { received } = *state else {
            panic!("{state:?}")
        };
        assert!(
            received >= last && received <= h.download.size(),
            "progress never goes back or past the size"
        );
        last = received;
    }
    assert_eq!(h.server.transports_made(), 1);
}

#[test]
fn start_does_nothing_when_the_model_is_installed() {
    let (_scratch, h) = run("installed", |_| {});
    h.download.start();
    h.download.wait();
    let requests = h.server.requests().len();
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    assert_eq!(h.server.requests().len(), requests);

    // A new download for the same store starts installed.
    let files = model_files();
    let again = harness(
        h.store.directory().parent().unwrap(),
        &files,
        Server::with(&files),
        PATIENT,
        None,
    );
    assert_eq!(again.download.state(), DownloadState::Installed);
}

#[test]
fn a_cut_off_download_goes_on_from_its_part_with_a_range() {
    let (_scratch, h) = run("resume", |s| {
        s.plan(
            EXPORT,
            vec![
                Behaviour::CutAfter(100_000),
                Behaviour::Serve { ranges: true },
            ],
        )
    });
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Connection)
    );
    assert!(!h.store.is_installed());
    assert!(h.store.bytes_on_disk() >= 100_000, "what arrived is kept");

    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    let export = h.server.requests_for(EXPORT);
    assert_eq!(export.len(), 2);
    assert_eq!(header(&export[1], "Range"), Some("bytes=100000-"));
    // The manifest, finished in the first run, is not fetched again.
    assert_eq!(h.server.requests_for("manifest.json").len(), 1);
    assert_eq!(
        std::fs::read(h.store.directory().join(EXPORT)).unwrap(),
        model_files()[EXPORT]
    );
}

#[test]
fn a_server_that_ignores_the_range_sends_the_file_again_from_its_start() {
    let (_scratch, h) = run("no-ranges", |s| {
        s.plan(
            EXPORT,
            vec![
                Behaviour::CutAfter(70_000),
                Behaviour::Serve { ranges: false },
            ],
        )
    });
    h.download.start();
    h.download.wait();
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    assert_eq!(
        header(&h.server.requests_for(EXPORT)[1], "Range"),
        Some("bytes=70000-")
    );
    assert_eq!(
        std::fs::read(h.store.directory().join(EXPORT)).unwrap(),
        model_files()[EXPORT]
    );
}

#[test]
fn a_range_the_server_refuses_is_asked_for_whole_once() {
    let (_scratch, h) = run("416", |s| {
        s.plan(
            EXPORT,
            vec![Behaviour::CutAfter(50_000), Behaviour::RefuseRange],
        )
    });
    h.download.start();
    h.download.wait();
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    let export = h.server.requests_for(EXPORT);
    assert_eq!(export.len(), 3);
    assert_eq!(header(&export[1], "Range"), Some("bytes=50000-"));
    assert_eq!(header(&export[2], "Range"), None);
}

#[test]
fn a_second_refused_range_or_a_wrong_range_is_the_servers_failure() {
    // 416 to a request without a range.
    let (_scratch, h) = run("416-twice", |s| {
        s.plan(
            EXPORT,
            vec![Behaviour::CutAfter(50_000), Behaviour::Status(416)],
        )
    });
    h.download.start();
    h.download.wait();
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Server)
    );

    let (_scratch, h) = run("wrong-range", |s| {
        s.plan(
            EXPORT,
            vec![Behaviour::CutAfter(50_000), Behaviour::WrongRange],
        )
    });
    h.download.start();
    h.download.wait();
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Server)
    );
}

#[test]
fn redirects_are_followed_to_https_five_times_at_most() {
    let cdn = "https://cdn.example/blobs/abc?sig=1";
    let (_scratch, h) = run("redirect", |s| {
        s.put(cdn, model_files()[EXPORT].clone());
        s.plan(
            EXPORT,
            vec![Behaviour::Redirect(
                302,
                Some("/acme/tiny/resolve/0123abcd/compat/moved".into()),
            )],
        );
        // Absolute path, then a relative path with a dot segment, then scheme-relative, then absolute.
        s.plan_url(
            "https://models.example/acme/tiny/resolve/0123abcd/compat/moved",
            vec![Behaviour::Redirect(
                303,
                Some("../elsewhere/there#part".into()),
            )],
        );
        s.plan_url(
            "https://models.example/acme/tiny/resolve/0123abcd/elsewhere/there",
            vec![Behaviour::Redirect(
                301,
                Some("//mirror.example:8443/x".into()),
            )],
        );
        s.plan_url(
            "https://mirror.example:8443/x",
            vec![Behaviour::Redirect(307, Some(cdn.into()))],
        );
    });
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    let urls: Vec<String> = h
        .server
        .requests_for(EXPORT)
        .iter()
        .map(|r| r.url.clone())
        .collect();
    assert_eq!(urls.len(), 1);
    let followed: Vec<String> = h
        .server
        .requests()
        .iter()
        .map(|r| r.url.clone())
        .skip(1)
        .take(5)
        .collect();
    assert_eq!(
        followed,
        [
            format!("{SOURCE}/{EXPORT}"),
            "https://models.example/acme/tiny/resolve/0123abcd/compat/moved".to_owned(),
            "https://models.example/acme/tiny/resolve/0123abcd/elsewhere/there".to_owned(),
            "https://mirror.example:8443/x".to_owned(),
            cdn.to_owned(),
        ]
    );

    for (name, location) in [
        ("redirect-http", Some("http://cdn.example/x".to_owned())),
        ("redirect-none", None),
        ("redirect-empty", Some(String::new())),
        ("redirect-ftp", Some("ftp://cdn.example/x".to_owned())),
    ] {
        let (_scratch, h) = run(name, |s| {
            s.plan(EXPORT, vec![Behaviour::Redirect(301, location.clone())])
        });
        h.download.start();
        assert_eq!(
            h.download.wait(),
            DownloadState::Failed(DownloadFailure::Server),
            "{location:?}"
        );
    }

    // A loop: the sixth redirect is refused.
    let (_scratch, h) = run("redirect-loop", |s| {
        s.plan(EXPORT, vec![Behaviour::Redirect(308, Some(EXPORT.into()))])
    });
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Server)
    );
    assert_eq!(h.server.requests_for(EXPORT).len(), 6);
}

#[test]
fn an_error_answer_is_the_servers_failure() {
    for status in [404, 500, 403, 204, 206, 304, 300, 201, 199, 999] {
        let (_scratch, h) = run("status", |s| {
            s.plan(EXPORT, vec![Behaviour::Status(status)])
        });
        h.download.start();
        assert_eq!(
            h.download.wait(),
            DownloadState::Failed(DownloadFailure::Server),
            "{status}"
        );
    }
}

#[test]
fn wrong_bytes_fail_the_check_and_none_of_them_is_kept() {
    let size = model_files()[EXPORT].len();
    let (_scratch, h) = run("wrong-bytes", |s| {
        s.plan(EXPORT, vec![Behaviour::Bytes(common::noise(size, 99))])
    });
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Check)
    );
    assert!(!h.store.directory().join(EXPORT).exists());
    assert!(!h.store.is_installed());

    // A wrong manifest fails the same way, before anything else is fetched.
    let manifest_size = model_files()["manifest.json"].len();
    let (_scratch, h) = run("wrong-manifest", |s| {
        s.plan(
            "manifest.json",
            vec![Behaviour::Bytes(vec![b' '; manifest_size])],
        )
    });
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Check)
    );
    assert_eq!(h.server.requests().len(), 1);
}

#[test]
fn more_bytes_than_the_file_has_fail_the_check_before_they_are_written() {
    let size = model_files()[EXPORT].len();
    let (_scratch, h) = run("too-long", |s| {
        s.plan(EXPORT, vec![Behaviour::Declares(size as u64 + 1)])
    });
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Check)
    );
    assert!(!h.store.directory().join(EXPORT).exists());

    // No length declared, and a body that runs on.
    let mut longer = model_files()[EXPORT].clone();
    longer.extend_from_slice(b"more");
    let (_scratch, h) = run("runs-on", |s| {
        s.plan(EXPORT, vec![Behaviour::Undeclared]);
        s.put(&format!("{SOURCE}/{EXPORT}"), longer.clone());
    });
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Check)
    );
    assert!(h.store.bytes_on_disk() <= h.download.size());
}

#[test]
fn a_body_shorter_than_declared_is_a_dropped_connection() {
    let size = model_files()[EXPORT].len() as u64;
    // Declares one byte more than it sends, but not more than the file has room for once it is complete: the
    // check on length comes first, so this one declares the file's size and sends less.
    let (_scratch, h) = run("short", |s| {
        s.plan(EXPORT, vec![Behaviour::Declares(size)]);
        s.put(
            &format!("{SOURCE}/{EXPORT}"),
            model_files()[EXPORT][..1000].to_vec(),
        );
    });
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Connection)
    );
}

#[test]
fn no_connection_is_the_connections_failure() {
    let (_scratch, h) = run("unreachable", |s| {
        s.plan("manifest.json", vec![Behaviour::Unreachable])
    });
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Connection)
    );

    // A transport that cannot be made.
    let scratch = Scratch::new("no-transport");
    let files = model_files();
    let store = Arc::new(ModelStore::new(scratch.path(), common::pin_for(&files)));
    let download = Download::new(
        store,
        DownloadSetup {
            app_version: "0.0.1".into(),
            transport: Box::new(|| Err(std::io::Error::other("no session"))),
            free_space: Box::new(|_| None),
            on_change: Box::new(|_| {}),
            silence: PATIENT,
        },
    );
    download.start();
    assert_eq!(
        download.wait(),
        DownloadState::Failed(DownloadFailure::Connection)
    );
}

#[test]
fn a_silent_connection_is_given_up_as_dropped() {
    for (name, behaviour) in [
        ("silent-body", Behaviour::StallAfter(20_000)),
        ("silent-head", Behaviour::StallHead),
    ] {
        let scratch = Scratch::new(name);
        let files = model_files();
        let server = Server::with(&files);
        server.plan(EXPORT, vec![behaviour, Behaviour::Serve { ranges: true }]);
        let h = harness(
            scratch.path(),
            &files,
            server,
            Duration::from_millis(300),
            None,
        );
        let started = Instant::now();
        h.download.start();
        assert_eq!(
            h.download.wait(),
            DownloadState::Failed(DownloadFailure::Connection),
            "{name}"
        );
        let took = started.elapsed();
        assert!(
            took >= Duration::from_millis(300) && took < Duration::from_secs(5),
            "{name}: {took:?}"
        );
        // What arrived before the silence is kept.
        h.download.start();
        assert_eq!(h.download.wait(), DownloadState::Installed);
    }
}

#[test]
fn not_enough_free_space_fails_before_anything_is_sent() {
    let scratch = Scratch::new("disk");
    let files = model_files();
    let size: u64 = files.values().map(|b| b.len() as u64).sum();
    let h = harness(
        scratch.path(),
        &files,
        Server::with(&files),
        PATIENT,
        Some(size - 1),
    );
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Disk)
    );
    assert!(h.server.requests().is_empty());
    let h = harness(
        scratch.path(),
        &files,
        Server::with(&files),
        PATIENT,
        Some(size),
    );
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
}

#[test]
fn a_store_that_cannot_be_written_is_the_disks_failure() {
    let scratch = Scratch::new("unwritable");
    // The root is a file, so nothing can be made under it.
    let root = scratch.path().join("Models");
    std::fs::write(&root, b"not a directory").unwrap();
    let files = model_files();
    let h = harness(&root, &files, Server::with(&files), PATIENT, None);
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Disk)
    );
}

#[test]
fn cancel_stops_at_once_and_keeps_what_arrived() {
    let (_scratch, h) = run("cancel", |s| {
        s.plan(
            EXPORT,
            vec![
                Behaviour::StallAfter(40_000),
                Behaviour::Serve { ranges: true },
            ],
        )
    });
    h.download.start();
    // Wait until the stall has begun: the part holds its 40 000 bytes.
    let deadline = Instant::now() + PATIENT;
    while std::fs::metadata(h.store.directory().join(EXPORT)).map_or(0, |m| m.len()) < 40_000 {
        assert!(
            Instant::now() < deadline,
            "the download never reached the stall"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let cancelled = Instant::now();
    h.download.cancel();
    assert_eq!(h.download.wait(), DownloadState::Absent);
    assert!(cancelled.elapsed() < Duration::from_secs(1));

    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    assert_eq!(
        header(&h.server.requests_for(EXPORT)[1], "Range"),
        Some("bytes=40000-")
    );
}

#[test]
fn start_joins_a_run_in_progress_and_after_a_cancel_starts_a_new_one() {
    // The stalled run takes a moment to let go once cancelled, so the second start always comes while it does
    // (otherwise the cancelled run may end first and rightly report `Absent` before the new run begins).
    let (_scratch, h) = run("join", |s| {
        s.plan(
            EXPORT,
            vec![
                Behaviour::StallAfterLingering(10_000, Duration::from_millis(300)),
                Behaviour::Serve { ranges: true },
            ],
        )
    });
    h.download.start();
    h.download.start();
    let deadline = Instant::now() + PATIENT;
    while h.server.requests_for(EXPORT).is_empty() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    // Joined: still one transport, one request for the file.
    assert_eq!(h.server.transports_made(), 1);
    // Cancel, then start at once: a new run, which waits for the cancelled one and goes on from it.
    h.download.cancel();
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    assert_eq!(h.server.transports_made(), 2);
    let seen = states(&h);
    assert!(
        !seen.contains(&DownloadState::Absent),
        "the replaced run leaves the state to the new one: {seen:?}"
    );
}

#[test]
fn cancel_when_nothing_runs_changes_nothing() {
    let (_scratch, h) = run("idle-cancel", |_| {});
    h.download.cancel();
    assert_eq!(h.download.state(), DownloadState::Absent);
    assert!(states(&h).is_empty());
}

#[test]
fn a_file_complete_but_wrong_on_disk_is_fetched_again() {
    let scratch = Scratch::new("wrong-on-disk");
    let files = model_files();
    let h = harness(scratch.path(), &files, Server::with(&files), PATIENT, None);
    let mut wrong: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    wrong.insert(EXPORT.into(), common::noise(files[EXPORT].len(), 7));
    wrong.insert(
        "tokenizer/vocab.txt".into(),
        files["tokenizer/vocab.txt"].clone(),
    );
    // And one longer than the file can be.
    let mut long = files["tokenizer/tokenizer.model"].clone();
    long.push(0);
    wrong.insert("tokenizer/tokenizer.model".into(), long);
    common::write_files(&h.store.directory(), &wrong);
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    assert_eq!(h.server.requests_for(EXPORT).len(), 1);
    assert_eq!(h.server.requests_for("tokenizer/tokenizer.model").len(), 1);
    assert!(
        h.server.requests_for("tokenizer/vocab.txt").is_empty(),
        "a file that matches is kept"
    );
    for (path, bytes) in &files {
        assert_eq!(
            &std::fs::read(h.store.directory().join(path)).unwrap(),
            bytes,
            "{path}"
        );
    }
}

#[test]
fn what_threads_share_can_be_shared() {
    fn shared<T: Send + Sync>() {}
    shared::<Download>();
    shared::<ModelStore>();
    shared::<sorello_model::Export>();
    shared::<sorello_model::Pin>();
}

// ---------------------------------------------------------------------------------------------------------------
// A hostile server, cancellation at every point, and the disk.

fn every_request_carries_only_its_headers(h: &Harness) {
    for request in h.server.requests() {
        let names: Vec<&str> = request.headers.iter().map(|(n, _)| *n).collect();
        assert!(
            names == ["User-Agent", "Accept-Language"]
                || names == ["User-Agent", "Accept-Language", "Range"],
            "{request:?}"
        );
        assert_eq!(header(&request, "User-Agent"), Some("Sorello/0.0.1"));
        assert_eq!(header(&request, "Accept-Language"), Some("en"));
        assert!(request.url.starts_with("https://"), "{request:?}");
    }
}

#[test]
fn a_body_that_never_ends_is_cut_off_at_the_files_size() {
    let size = model_files()[EXPORT].len();
    let (_scratch, h) = run("endless", |s| s.plan(EXPORT, vec![Behaviour::Endless]));
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Check)
    );
    // Everything else the run read is the manifest; of the endless body it read at most one piece past the file.
    let manifest = model_files()["manifest.json"].len();
    assert!(
        h.server.body_bytes_read() <= manifest + size + 64 * 1024,
        "read {} bytes of a {size}-byte file",
        h.server.body_bytes_read()
    );
    assert!(!h.store.directory().join(EXPORT).exists());
}

#[test]
fn a_page_that_is_not_the_file_is_the_servers_failure_and_keeps_the_part() {
    // A proxy or portal that answers every request with a short page of its own, as a 200 with its own length.
    let page = b"<html>This site is blocked by your organisation.</html>".to_vec();
    let (_scratch, h) = run("page-fresh", |s| {
        s.plan(EXPORT, vec![Behaviour::Bytes(page.clone())])
    });
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Server)
    );
    assert_eq!(
        std::fs::metadata(h.store.directory().join(EXPORT)).map_or(0, |m| m.len()),
        0,
        "nothing of the page is written"
    );

    // The same page in answer to a request that continues a part: the part is kept as it was, and the next run
    // goes on from it once the real server answers.
    let (_scratch, h) = run("page-resume", |s| {
        s.plan(
            EXPORT,
            vec![
                Behaviour::CutAfter(100_000),
                Behaviour::Bytes(page.clone()),
                Behaviour::Serve { ranges: true },
            ],
        )
    });
    h.download.start();
    h.download.wait();
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Server)
    );
    assert_eq!(
        std::fs::read(h.store.directory().join(EXPORT)).unwrap(),
        model_files()[EXPORT][..100_000]
    );
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    let export = h.server.requests_for(EXPORT);
    assert_eq!(header(&export[2], "Range"), Some("bytes=100000-"));
}

#[test]
fn a_resumed_range_is_judged_by_what_the_server_says_it_sent() {
    let size = model_files()[EXPORT].len();
    let cases: Vec<(&str, Option<String>, Option<u64>, DownloadState)> = vec![
        // No Content-Range, or one that does not say where it starts.
        (
            "no-content-range",
            None,
            None,
            DownloadState::Failed(DownloadFailure::Server),
        ),
        (
            "star",
            Some(format!("bytes */{size}")),
            None,
            DownloadState::Failed(DownloadFailure::Server),
        ),
        (
            "backwards",
            Some(format!("bytes 50000-49999/{size}")),
            None,
            DownloadState::Failed(DownloadFailure::Server),
        ),
        (
            "not-bytes",
            Some(format!("items 50000-{}/{size}", size - 1)),
            None,
            DownloadState::Failed(DownloadFailure::Server),
        ),
        // From the wrong byte, before or after the part's end.
        (
            "earlier",
            Some(format!("bytes 0-{}/{size}", size - 1)),
            None,
            DownloadState::Failed(DownloadFailure::Server),
        ),
        // The right start with an unknown size is accepted.
        (
            "unknown-size",
            Some(format!("bytes 50000-{}/*", size - 1)),
            None,
            DownloadState::Installed,
        ),
        // A declared length that would take the file past its size fails the check.
        (
            "too-long",
            Some(format!("bytes 50000-{}/{size}", size - 1)),
            Some((size - 50_000 + 1) as u64),
            DownloadState::Failed(DownloadFailure::Check),
        ),
    ];
    for (name, content_range, length, expected) in cases {
        let (_scratch, h) = run(name, |s| {
            s.plan(
                EXPORT,
                vec![
                    Behaviour::CutAfter(50_000),
                    Behaviour::Partial {
                        content_range: content_range.clone(),
                        length,
                    },
                ],
            )
        });
        h.download.start();
        h.download.wait();
        h.download.start();
        assert_eq!(h.download.wait(), expected, "{name}");
    }
}

#[test]
fn a_redirect_keeps_the_request_as_it_was_and_the_range_is_judged_where_it_leads() {
    let cdn = "https://cdn.example/blobs/abc?sig=1&expires=2";
    let (_scratch, h) = run("redirect-range", |s| {
        s.put(cdn, model_files()[EXPORT].clone());
        s.plan(
            EXPORT,
            vec![
                Behaviour::CutAfter(30_000),
                Behaviour::Redirect(302, Some(cdn.into())),
            ],
        );
        s.plan_url(cdn, vec![Behaviour::Serve { ranges: true }]);
    });
    h.download.start();
    h.download.wait();
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    let to_cdn: Vec<_> = h
        .server
        .requests()
        .into_iter()
        .filter(|r| r.url == cdn)
        .collect();
    assert_eq!(to_cdn.len(), 1);
    assert_eq!(header(&to_cdn[0], "Range"), Some("bytes=30000-"));
    every_request_carries_only_its_headers(&h);
}

#[test]
fn a_redirect_that_would_leave_https_or_carry_credentials_is_refused() {
    for location in [
        "http://cdn.example/x",
        "HTTP://cdn.example/x",
        "https://user:secret@cdn.example/x",
        "https://@cdn.example/x",
        "https://cdn.example\\@evil.example/x",
        "https://cdn.example/x\r\nX-Injected: 1",
        "https://cdn.example/x y",
        "https:/cdn.example/x",
        "https://",
        "https://:443/x",
        "javascript:alert(1)",
        "file:///etc/passwd",
        "data:text/plain,x",
        "//user@cdn.example/x",
        "\\\\cdn.example\\x",
        "//",
        "///x",
    ] {
        let (_scratch, h) = run("redirect-refused", |s| {
            s.plan(
                EXPORT,
                vec![Behaviour::Redirect(302, Some(location.into()))],
            )
        });
        h.download.start();
        assert_eq!(
            h.download.wait(),
            DownloadState::Failed(DownloadFailure::Server),
            "{location:?}"
        );
        // Nothing was sent after the refused redirect, not even the same request again.
        assert_eq!(
            h.server.requests().last().map(|r| r.url.clone()),
            Some(format!("{SOURCE}/{EXPORT}")),
            "{location:?}"
        );
        assert_eq!(h.server.requests_for(EXPORT).len(), 1, "{location:?}");
    }
}

#[test]
fn a_relative_redirect_resolves_against_the_address_it_came_from() {
    let (_scratch, h) = run("redirect-relative", |s| {
        s.plan(
            EXPORT,
            vec![Behaviour::Redirect(307, Some("?download=1".into()))],
        );
        s.put(
            &format!("{SOURCE}/{EXPORT}?download=1"),
            model_files()[EXPORT].clone(),
        );
        s.plan_url(
            &format!("{SOURCE}/{EXPORT}?download=1"),
            vec![Behaviour::Redirect(
                308,
                Some("../../../../../../../x/./y".into()),
            )],
        );
        s.put("https://models.example/x/y", model_files()[EXPORT].clone());
    });
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    let urls: Vec<String> = h.server.requests().iter().map(|r| r.url.clone()).collect();
    assert!(
        urls.contains(&format!("{SOURCE}/{EXPORT}?download=1")),
        "{urls:?}"
    );
    assert!(
        urls.contains(&"https://models.example/x/y".to_owned()),
        "{urls:?}"
    );
}

#[test]
fn the_version_cannot_add_a_header_or_say_more_than_the_version() {
    let scratch = Scratch::new("version");
    let files = model_files();
    let server = Server::with(&files);
    let store = Arc::new(ModelStore::new(scratch.path(), common::pin_for(&files)));
    let download = Download::new(
        store,
        DownloadSetup {
            app_version: "1.2.3-beta+4 (Windows 11; Jo's PC)\r\nCookie: x".into(),
            transport: server.factory(),
            free_space: Box::new(|_| None),
            on_change: Box::new(|_| {}),
            silence: PATIENT,
        },
    );
    download.start();
    assert_eq!(download.wait(), DownloadState::Installed);
    for request in server.requests() {
        assert_eq!(
            header(&request, "User-Agent"),
            Some("Sorello/1.2.3-beta+4Windows11JosPCCookiex")
        );
        assert_eq!(request.headers.len(), 2);
    }
}

#[test]
fn a_body_that_keeps_arriving_slowly_is_not_silence() {
    // Each piece comes well inside the silence limit, the whole file takes several times it.
    let scratch = Scratch::new("trickle");
    let mut files = model_files();
    files.insert(EXPORT.into(), common::noise(24_000, 5));
    let server = Server::with(&files);
    // Twelve pieces 250 ms apart against a limit of 1.5 s: wide margins, so a loaded machine does not fail it.
    server.plan(
        EXPORT,
        vec![Behaviour::Trickle {
            piece: 2_000,
            pause: Duration::from_millis(250),
        }],
    );
    let h = harness(
        scratch.path(),
        &files,
        server,
        Duration::from_millis(1_500),
        None,
    );
    let started = Instant::now();
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    assert!(started.elapsed() > Duration::from_millis(3_000));
}

#[test]
fn progress_comes_at_most_ten_times_a_second() {
    let scratch = Scratch::new("pace");
    let mut files = model_files();
    files.insert(EXPORT.into(), common::noise(200_000, 6));
    let server = Server::with(&files);
    server.plan(
        EXPORT,
        vec![Behaviour::Trickle {
            piece: 1_000,
            pause: Duration::from_millis(5),
        }],
    );
    let h = harness(scratch.path(), &files, server, PATIENT, None);
    let started = Instant::now();
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    let took = started.elapsed().as_secs_f64();
    let reports = states(&h)
        .iter()
        .filter(|s| matches!(s, DownloadState::Downloading { .. }))
        .count();
    // 200 pieces over about a second: ten a second, plus the first.
    assert!(
        (reports as f64) <= took * 10.0 + 2.0,
        "{reports} reports in {took:.2} s"
    );
    assert!(reports >= 3, "{reports}");
}

#[test]
fn cancel_while_waiting_for_the_head_stops_at_once() {
    let (_scratch, h) = run("cancel-head", |s| {
        s.plan(
            EXPORT,
            vec![Behaviour::StallHead, Behaviour::Serve { ranges: true }],
        )
    });
    h.download.start();
    let deadline = Instant::now() + PATIENT;
    while h.server.requests_for(EXPORT).is_empty() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let cancelled = Instant::now();
    h.download.cancel();
    assert_eq!(h.download.wait(), DownloadState::Absent);
    assert!(cancelled.elapsed() < Duration::from_secs(1));
    assert_eq!(h.server.requests_for(EXPORT).len(), 1);
}

#[test]
fn cancel_before_the_transport_exists_sends_nothing() {
    let scratch = Scratch::new("cancel-early");
    let files = model_files();
    let server = Server::with(&files);
    let (made, gate) = std::sync::mpsc::channel::<()>();
    let gate = std::sync::Mutex::new(gate);
    let factory = server.factory();
    let store = Arc::new(ModelStore::new(scratch.path(), common::pin_for(&files)));
    let (entered, entering) = std::sync::mpsc::channel::<()>();
    let entered = std::sync::Mutex::new(entered);
    let download = Download::new(
        store,
        DownloadSetup {
            app_version: "0.0.1".into(),
            // Blocks until the test lets it go, after cancelling.
            transport: Box::new(move || {
                let _ = entered.lock().unwrap().send(());
                let _ = gate.lock().unwrap().recv();
                factory()
            }),
            free_space: Box::new(|_| None),
            on_change: Box::new(|_| {}),
            silence: PATIENT,
        },
    );
    download.start();
    entering.recv_timeout(PATIENT).unwrap();
    download.cancel();
    made.send(()).unwrap();
    assert_eq!(download.wait(), DownloadState::Absent);
    assert!(server.requests().is_empty(), "{:?}", server.requests());
}

#[test]
fn dropping_the_download_aborts_its_connection() {
    let (_scratch, h) = run("drop", |s| s.plan(EXPORT, vec![Behaviour::StallHead]));
    h.download.start();
    let deadline = Instant::now() + PATIENT;
    while h.server.requests_for(EXPORT).is_empty() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let server = h.server.clone();
    drop(h);
    assert!(server.aborts() >= 1);
}

#[test]
fn a_file_that_cannot_be_written_is_the_disks_failure_and_the_files_before_it_stay() {
    let scratch = Scratch::new("unwritable-file");
    let files = model_files();
    let h = harness(scratch.path(), &files, Server::with(&files), PATIENT, None);
    // A directory where the tensor file goes.
    std::fs::create_dir_all(h.store.directory().join(EXPORT).join("in-the-way")).unwrap();
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Disk)
    );
    assert_eq!(
        std::fs::read(h.store.directory().join("manifest.json")).unwrap(),
        files["manifest.json"]
    );
    assert!(!h.store.is_installed());
}

#[test]
fn free_space_counts_what_is_already_on_disk() {
    let scratch = Scratch::new("disk-part");
    let files = model_files();
    // An earlier run left the manifest and part of the tensor file.
    let mut earlier = BTreeMap::new();
    earlier.insert("manifest.json".to_owned(), files["manifest.json"].clone());
    earlier.insert(EXPORT.to_owned(), files[EXPORT][..100_000].to_vec());
    let size: u64 = files.values().map(|b| b.len() as u64).sum();
    let needed = size - files["manifest.json"].len() as u64 - 100_000;
    for (free, expected) in [
        (needed - 1, DownloadState::Failed(DownloadFailure::Disk)),
        (needed, DownloadState::Installed),
    ] {
        let h = harness(
            scratch.path(),
            &files,
            Server::with(&files),
            PATIENT,
            Some(free),
        );
        common::write_files(&h.store.directory(), &earlier);
        h.download.start();
        assert_eq!(h.download.wait(), expected, "{free}");
        if expected != DownloadState::Installed {
            assert!(h.server.requests().is_empty());
        }
    }
}

#[test]
fn a_refused_range_and_then_a_cut_off_goes_on_from_the_new_part() {
    let (_scratch, h) = run("416-cut", |s| {
        s.plan(
            EXPORT,
            vec![
                Behaviour::CutAfter(50_000),
                Behaviour::Status(416),
                Behaviour::CutAfter(20_000),
                Behaviour::Serve { ranges: true },
            ],
        )
    });
    h.download.start();
    h.download.wait();
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Connection)
    );
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    let export = h.server.requests_for(EXPORT);
    assert_eq!(header(&export[3], "Range"), Some("bytes=20000-"));
}

#[test]
fn refresh_changes_nothing_while_a_run_is_going() {
    let (_scratch, h) = run("refresh-running", |s| {
        s.plan(
            EXPORT,
            vec![
                Behaviour::StallAfter(1000),
                Behaviour::Serve { ranges: true },
            ],
        )
    });
    h.download.start();
    let deadline = Instant::now() + PATIENT;
    while h.server.requests_for(EXPORT).is_empty() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    // Even if the store says installed meanwhile (another writer), the run's state stands until it ends.
    std::fs::write(
        h.store.directory().join(".sorello-complete"),
        h.store.pin().identity(),
    )
    .unwrap();
    h.download.refresh();
    assert!(matches!(
        h.download.state(),
        DownloadState::Downloading { .. }
    ));
    h.download.cancel();
    h.download.wait();
}

#[test]
fn refresh_leaves_a_failure_as_it_is() {
    let (_scratch, h) = run("refresh-failed", |s| {
        s.plan(EXPORT, vec![Behaviour::Status(500)])
    });
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Server)
    );
    h.download.refresh();
    assert_eq!(
        h.download.state(),
        DownloadState::Failed(DownloadFailure::Server),
        "refresh changes the state only from or to Installed"
    );
}

#[test]
fn start_with_the_model_installed_opens_no_connection_and_reports_no_progress() {
    let (_scratch, h) = run("installed-quiet", |_| {});
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    let _ = states(&h);
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    assert_eq!(h.server.transports_made(), 1);
    assert_eq!(states(&h), [], "no state changed");
}

/// `wait()` on another thread, given up after `limit`: `None` if the download never came to rest.
fn wait_at_most(download: Arc<Download>, limit: Duration) -> Option<DownloadState> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(download.wait());
    });
    receiver.recv_timeout(limit).ok()
}

#[test]
fn a_file_changed_behind_the_runs_back_never_breaks_its_count() {
    // While the manifest arrives slowly, something else puts a complete but wrong tensor file in the store. The run
    // finds it, throws it away and fetches the file; the bytes it reports never go past the model's size, and the
    // run comes to rest.
    let scratch = Scratch::new("changed-behind");
    let files = model_files();
    let server = Server::with(&files);
    server.plan(
        "manifest.json",
        vec![Behaviour::Trickle {
            piece: 4,
            pause: Duration::from_millis(20),
        }],
    );
    let h = harness(scratch.path(), &files, server, PATIENT, None);
    let size = h.download.size();
    let directory = h.store.directory();
    let download = Arc::new(h.download);
    download.start();
    let deadline = Instant::now() + PATIENT;
    while h.server.requests_for("manifest.json").is_empty() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    std::fs::write(
        directory.join(EXPORT),
        common::noise(files[EXPORT].len(), 77),
    )
    .unwrap();
    assert_eq!(
        wait_at_most(download.clone(), Duration::from_secs(10)),
        Some(DownloadState::Installed)
    );
    for state in h.states.try_iter() {
        if let DownloadState::Downloading { received } = state {
            assert!(received <= size, "{received} of {size}");
        }
    }
}

/// A transport whose `send` panics: an adapter's bug.
struct Panicking;

impl sorello_model::Transport for Panicking {
    fn send(&self, _: &sorello_model::Request) -> std::io::Result<sorello_model::Response> {
        panic!("a transport's own bug (this panic is expected by the test)");
    }
    fn abort(&self) {}
}

#[test]
fn a_run_whose_thread_dies_still_comes_to_rest() {
    // Whatever goes wrong on the run's thread, `wait()` (which the app calls when it quits) returns, and a new
    // `start()` is possible.
    let scratch = Scratch::new("panicking");
    let files = model_files();
    let store = Arc::new(ModelStore::new(scratch.path(), common::pin_for(&files)));
    let download = Arc::new(Download::new(
        store,
        DownloadSetup {
            app_version: "0.0.1".into(),
            transport: Box::new(|| Ok(Box::new(Panicking) as Box<dyn sorello_model::Transport>)),
            free_space: Box::new(|_| None),
            on_change: Box::new(|_| {}),
            silence: PATIENT,
        },
    ));
    download.start();
    let rested = wait_at_most(download.clone(), Duration::from_secs(5));
    assert!(
        matches!(rested, Some(DownloadState::Failed(_))),
        "{rested:?}"
    );
    download.start();
    assert!(matches!(
        wait_at_most(download.clone(), Duration::from_secs(5)),
        Some(DownloadState::Failed(_))
    ));
}

#[test]
fn cancelling_the_run_waiting_behind_a_cancelled_one_stops_both() {
    // The first run takes a moment to let go, so the second start always queues behind it.
    let (_scratch, h) = run("cancel-both", |s| {
        s.plan(
            EXPORT,
            vec![
                Behaviour::StallAfterLingering(1_000, Duration::from_millis(300)),
                Behaviour::Serve { ranges: true },
            ],
        )
    });
    h.download.start();
    let deadline = Instant::now() + PATIENT;
    while h.server.requests_for(EXPORT).is_empty() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    h.download.cancel();
    h.download.start();
    h.download.cancel();
    let asked = h.server.requests().len();
    assert_eq!(h.download.wait(), DownloadState::Absent);
    assert_eq!(
        h.server.requests().len(),
        asked,
        "the new run fetches nothing"
    );
    assert_eq!(
        h.server.transports_made(),
        1,
        "only the first run made a transport"
    );
    assert!(!h.store.is_installed());
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
}

#[test]
fn a_download_cut_off_by_quitting_goes_on_at_the_next_launch() {
    let scratch = Scratch::new("quit");
    let files = model_files();
    let server = Server::with(&files);
    server.plan(
        EXPORT,
        vec![
            Behaviour::StallAfter(60_000),
            Behaviour::Serve { ranges: true },
        ],
    );
    let h = harness(scratch.path(), &files, server.clone(), PATIENT, None);
    h.download.start();
    let deadline = Instant::now() + PATIENT;
    while std::fs::metadata(h.store.directory().join(EXPORT)).map_or(0, |m| m.len()) < 60_000 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    // Quitting: the download is dropped, and the app waits for nothing.
    drop(h);
    let next = harness(scratch.path(), &files, server.clone(), PATIENT, None);
    assert_eq!(next.download.state(), DownloadState::Absent);
    next.download.start();
    assert_eq!(next.download.wait(), DownloadState::Installed);
    let export = server.requests_for(EXPORT);
    assert_eq!(
        header(export.last().unwrap(), "Range"),
        Some("bytes=60000-")
    );
    assert_eq!(server.requests_for("manifest.json").len(), 1);
}

#[test]
fn a_partial_answer_to_a_request_for_the_whole_file_is_the_servers_failure() {
    // Nothing on disk, so no range was asked for: only a 200 is the file, even a 206 that claims to start at 0.
    let size = model_files()[EXPORT].len();
    let (_scratch, h) = run("206-fresh", |s| {
        s.plan(
            EXPORT,
            vec![Behaviour::Partial {
                content_range: Some(format!("bytes 0-{}/{size}", size - 1)),
                length: Some(size as u64),
            }],
        )
    });
    h.download.start();
    assert_eq!(
        h.download.wait(),
        DownloadState::Failed(DownloadFailure::Server)
    );
    assert_eq!(header(&h.server.requests_for(EXPORT)[0], "Range"), None);
}

#[test]
fn cancel_while_a_part_is_being_hashed_stops_at_once() {
    // A 64 MiB part of a 128 MiB file: hashing it before it is continued takes seconds here, and a cancel stops it
    // within a block, before anything is asked for.
    let scratch = Scratch::new("cancel-hashing");
    let files = model_files();
    let mut pin = common::pin_json(&files, SOURCE);
    for file in pin["files"].as_array_mut().unwrap() {
        if file["path"] == EXPORT {
            file["bytes"] = serde_json::json!(128u64 << 20);
            file["sha256"] = serde_json::json!("ab".repeat(32));
        }
    }
    let pin = sorello_model::Pin::parse(&serde_json::to_vec(&pin).unwrap()).unwrap();
    let server = Server::with(&files);
    let store = Arc::new(ModelStore::new(scratch.path(), pin));
    std::fs::create_dir_all(store.directory()).unwrap();
    std::fs::File::create(store.directory().join(EXPORT))
        .unwrap()
        .set_len(64 << 20)
        .unwrap();
    let download = Download::new(
        store,
        DownloadSetup {
            app_version: "0.0.1".into(),
            transport: server.factory(),
            free_space: Box::new(|_| None),
            on_change: Box::new(|_| {}),
            silence: Duration::from_secs(60),
        },
    );
    download.start();
    let deadline = Instant::now() + PATIENT;
    while server.requests_for("manifest.json").is_empty() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(50));
    let cancelled = Instant::now();
    download.cancel();
    assert_eq!(download.wait(), DownloadState::Absent);
    assert!(
        cancelled.elapsed() < Duration::from_millis(1_000),
        "{:?}",
        cancelled.elapsed()
    );
    assert!(server.requests_for(EXPORT).is_empty());
}

#[test]
fn a_part_emptied_behind_the_runs_back_never_takes_progress_past_the_size() {
    // The run counts a part that something else then empties: it fetches the whole file, and what it reports
    // still never goes past the model's size.
    let scratch = Scratch::new("emptied-behind");
    let files = model_files();
    let server = Server::with(&files);
    server.plan(
        "manifest.json",
        vec![Behaviour::Trickle {
            piece: 4,
            pause: Duration::from_millis(20),
        }],
    );
    let h = harness(scratch.path(), &files, server, PATIENT, None);
    let size = h.download.size();
    let directory = h.store.directory();
    let mut part = BTreeMap::new();
    part.insert(EXPORT.to_owned(), files[EXPORT][..250_000].to_vec());
    common::write_files(&directory, &part);
    let download = Arc::new(h.download);
    download.start();
    let deadline = Instant::now() + PATIENT;
    while h.server.requests_for("manifest.json").is_empty() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    std::fs::write(directory.join(EXPORT), b"").unwrap();
    assert_eq!(
        wait_at_most(download.clone(), Duration::from_secs(10)),
        Some(DownloadState::Installed)
    );
    for state in h.states.try_iter() {
        if let DownloadState::Downloading { received } = state {
            assert!(received <= size, "{received} of {size}");
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Two downloads of one store, hashing that is not silence, links in the store, and a cancel while a file is held

/// A second download of `h`'s store, through the same server.
fn second_download(h: &Harness) -> (Download, std::sync::mpsc::Receiver<DownloadState>) {
    let (sender, states) = std::sync::mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    let download = Download::new(
        h.store.clone(),
        DownloadSetup {
            app_version: "0.0.1".into(),
            transport: h.server.factory(),
            free_space: Box::new(|_| None),
            on_change: Box::new(move |state| {
                let _ = sender.lock().unwrap().send(state);
            }),
            silence: PATIENT,
        },
    );
    (download, states)
}

#[test]
fn a_second_download_of_one_store_waits_then_finds_the_model() {
    // As on the Mac (`aSecondProcessWaitsAndFindsTheModel`): two downloads never write the same files at once.
    let (_scratch, h) = run("second-waits", |s| {
        s.plan(
            "manifest.json",
            vec![Behaviour::Trickle {
                piece: 4,
                pause: Duration::from_millis(20),
            }],
        )
    });
    let (second, _) = second_download(&h);
    h.download.start();
    let deadline = Instant::now() + PATIENT;
    while h.server.requests_for("manifest.json").is_empty() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    second.start();
    assert!(matches!(second.state(), DownloadState::Downloading { .. }));
    assert_eq!(h.download.wait(), DownloadState::Installed);
    assert_eq!(second.wait(), DownloadState::Installed);
    for path in model_files().keys() {
        assert_eq!(
            h.server.requests_for(path).len(),
            1,
            "{path} was fetched once"
        );
    }
    assert!(h.store.is_installed());
}

#[test]
fn a_download_waiting_for_another_gives_way_to_a_cancel_at_once() {
    let (_scratch, h) = run("second-cancelled", |s| {
        s.plan(
            EXPORT,
            vec![
                Behaviour::StallAfter(10_000),
                Behaviour::Serve { ranges: true },
            ],
        )
    });
    let (second, _) = second_download(&h);
    h.download.start();
    let deadline = Instant::now() + PATIENT;
    while h.server.requests_for(EXPORT).is_empty() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    second.start();
    std::thread::sleep(Duration::from_millis(50));
    let cancelled = Instant::now();
    second.cancel();
    assert_eq!(second.wait(), DownloadState::Absent);
    assert!(
        cancelled.elapsed() < Duration::from_millis(500),
        "{:?}",
        cancelled.elapsed()
    );
    assert!(
        matches!(h.download.state(), DownloadState::Downloading { .. }),
        "the first goes on"
    );
    h.download.cancel();
    assert_eq!(h.download.wait(), DownloadState::Absent);
    assert_eq!(
        h.server.requests_for("manifest.json").len(),
        1,
        "the second sent nothing"
    );
}

/// How long hashing the file at `path` takes here and now, a block at a time as the download hashes.
fn time_to_hash(path: &std::path::Path) -> Duration {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let started = Instant::now();
    let mut file = std::fs::File::open(path).unwrap();
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let count = file.read(&mut buffer).unwrap();
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    let _ = hasher.finalize();
    started.elapsed()
}

/// A store whose tensor file is pinned at `pinned` bytes (with a hash nothing has) and has `on_disk` bytes of it
/// there already (a sparse file), a server that answers that file with a 500, and a download whose silence limit is
/// a quarter of the time hashing what is on disk takes here and now (200 ms at least).
fn slow_to_hash(name: &str, on_disk: u64, pinned: u64) -> (Scratch, Download, Server, Duration) {
    let scratch = Scratch::new(name);
    let files = model_files();
    let mut pin = common::pin_json(&files, SOURCE);
    for file in pin["files"].as_array_mut().unwrap() {
        if file["path"] == EXPORT {
            file["bytes"] = serde_json::json!(pinned);
            file["sha256"] = serde_json::json!("ab".repeat(32));
        }
    }
    let pin = sorello_model::Pin::parse(&serde_json::to_vec(&pin).unwrap()).unwrap();
    let server = Server::with(&files);
    server.plan(EXPORT, vec![Behaviour::Status(500)]);
    let store = Arc::new(ModelStore::new(scratch.path(), pin));
    std::fs::create_dir_all(store.directory()).unwrap();
    let path = store.directory().join(EXPORT);
    std::fs::File::create(&path)
        .unwrap()
        .set_len(on_disk)
        .unwrap();
    let silence = (time_to_hash(&path) / 4).max(Duration::from_millis(200));
    let download = Download::new(
        store,
        DownloadSetup {
            app_version: "0.0.1".into(),
            transport: server.factory(),
            free_space: Box::new(|_| None),
            on_change: Box::new(|_| {}),
            silence,
        },
    );
    (scratch, download, server, silence)
}

#[test]
fn hashing_what_is_on_disk_is_not_silence() {
    // A 2 GiB part, and then a complete 2 GiB file whose hash is wrong. The silence limit is a quarter of the time
    // hashing either takes on this machine at this moment, so hashing always outlasts it (a run that counted hashing
    // as silence would always fail), and a loaded machine that slows the hashing lengthens the limit with it. The run
    // is alive throughout, and the server's 500 is what ends it.
    let gib = 1u64 << 30;
    for (name, on_disk, pinned) in [
        ("hash-part", 2 * gib, 4 * gib),
        ("hash-whole", 2 * gib, 2 * gib),
    ] {
        let (_scratch, download, server, silence) = slow_to_hash(name, on_disk, pinned);
        download.start();
        assert_eq!(
            download.wait(),
            DownloadState::Failed(DownloadFailure::Server),
            "{name}, with a silence limit of {silence:?}"
        );
        assert_eq!(server.requests_for(EXPORT).len(), 1, "{name}");
    }
}

#[cfg(unix)]
#[test]
fn a_link_in_the_store_is_never_written_through() {
    // A file of the model, and the tokenizer's folder, are links to things outside the store. The download writes
    // only inside the store: it removes each link, never what it leads to, and installs the model.
    let scratch = Scratch::new("written-through");
    let elsewhere = Scratch::new("written-through-elsewhere");
    let files = model_files();
    let h = harness(scratch.path(), &files, Server::with(&files), PATIENT, None);
    let directory = h.store.directory();
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(elsewhere.path().join("export"), b"not the store's").unwrap();
    std::fs::create_dir_all(elsewhere.path().join("tokenizer")).unwrap();
    std::fs::write(elsewhere.path().join("tokenizer/vocab.txt"), b"nor this").unwrap();
    std::os::unix::fs::symlink(elsewhere.path().join("export"), directory.join(EXPORT)).unwrap();
    std::os::unix::fs::symlink(
        elsewhere.path().join("tokenizer"),
        directory.join("tokenizer"),
    )
    .unwrap();

    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    assert_eq!(
        std::fs::read(elsewhere.path().join("export")).unwrap(),
        b"not the store's"
    );
    assert_eq!(
        std::fs::read(elsewhere.path().join("tokenizer/vocab.txt")).unwrap(),
        b"nor this"
    );
    let names: Vec<_> = std::fs::read_dir(elsewhere.path().join("tokenizer"))
        .unwrap()
        .collect();
    assert_eq!(names.len(), 1, "nothing was added outside the store");
    for (path, bytes) in &files {
        let at = directory.join(path);
        assert!(
            !std::fs::symlink_metadata(&at)
                .unwrap()
                .file_type()
                .is_symlink(),
            "{path}"
        );
        assert_eq!(&std::fs::read(&at).unwrap(), bytes, "{path}");
    }
}

#[cfg(unix)]
#[test]
fn a_link_where_the_marker_goes_is_no_marker_and_is_never_written_through() {
    let scratch = Scratch::new("marker-link");
    let elsewhere = Scratch::new("marker-link-elsewhere");
    let files = model_files();
    let h = harness(scratch.path(), &files, Server::with(&files), PATIENT, None);
    let directory = h.store.directory();
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(elsewhere.path().join("marker"), h.store.pin().identity()).unwrap();
    std::os::unix::fs::symlink(
        elsewhere.path().join("marker"),
        directory.join(".sorello-complete"),
    )
    .unwrap();
    assert!(
        !h.store.is_installed(),
        "a marker reached through a link is no marker"
    );
    h.download.start();
    assert_eq!(h.download.wait(), DownloadState::Installed);
    assert_eq!(
        std::fs::read(elsewhere.path().join("marker")).unwrap(),
        h.store.pin().identity().as_bytes()
    );
    assert!(h.store.is_installed());
}

/// Windows only: an operation another process blocks gives way to a cancel at once, not after its 5 s of patience.
#[cfg(windows)]
#[test]
fn a_cancel_is_not_kept_waiting_by_a_file_another_process_holds() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let (_scratch, h) = run("held-cancel", |_| {});
    let directory = h.store.directory();
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join(EXPORT), b"a part").unwrap();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(directory.join(EXPORT))
        .unwrap();
    h.download.start();
    std::thread::sleep(Duration::from_millis(300));
    let cancelled = Instant::now();
    h.download.cancel();
    assert_eq!(h.download.wait(), DownloadState::Absent);
    assert!(
        cancelled.elapsed() < Duration::from_millis(500),
        "{:?}",
        cancelled.elapsed()
    );
    drop(held);
}
